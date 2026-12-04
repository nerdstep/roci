//! Prints live readings, to try out the samplers and detectors before there's an app.

use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader, BufWriter, Write},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use roci_core::{
    busy, changes, findings,
    meter::Meter,
    overlay::{Corner, Overlay},
    process,
    recorder::{self, Command, Recorder},
    recording::{self, Writer},
    samplers::{
        self, attention, mouse, ports,
        processes::{self, Id},
        wifi,
    },
    services,
    skips::Skips,
    startup,
};

const USAGE: &str = "\
probe mouse [seconds] [recording.csv]   how often mouse reports go missing
probe replay <recording.csv>            the same, from a recording
probe wifi                              the Wi-Fi band and signal
probe displays                          resolution and refresh rate
probe drives                            what the drives say about their health
probe ports                             the processes using the most ports
probe hardware                          memory speed, network cables and power mode
probe busy [seconds]                    the processes using the most CPU
probe now [seconds]                     what the PC is doing, and how long it takes to see
probe overlay [seconds]                 shows the overlay, and says what it costs
probe record <seconds> <recording.jsonl> what makes the PC slow: pretends it's lagging
probe findings <recording.jsonl>        the same, from a recording
probe changes [days]                    what was installed or went wrong lately
probe startup                           what starts at sign-in, and its cost since
probe services                          dev servers and tools that are running
probe stop <process id> [--yes]         stops one of those, and what it started";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["mouse"] => watch_mouse(15, None),
        ["mouse", seconds] => watch_mouse(number(seconds)?, None),
        ["mouse", seconds, recording] => watch_mouse(number(seconds)?, Some(recording)),
        ["replay", recording] => replay(recording),
        ["wifi"] => {
            println!("{:?}", wifi::sample()?);
            Ok(())
        }
        ["displays"] => {
            for d in samplers::display::sample()? {
                let most = samplers::display::fastest(&d);
                println!("{}: {}x{} at {} Hz of {most:?}", d.name, d.width, d.height, d.hz);
            }
            Ok(())
        }
        ["drives"] => {
            samplers::health::sample().iter().for_each(|d| println!("{}: {:?}", d.name, d.report));
            Ok(())
        }
        ["ports"] => show_ports(),
        ["hardware"] => {
            let modules = samplers::memory::sample();
            println!("{modules:?}\n{:?}", samplers::memory::speeds(&modules));
            println!("{:?}\n{:?}", samplers::system::wired()?, samplers::power::sample());
            Ok(())
        }
        ["busy"] => show_busy(5),
        ["busy", seconds] => show_busy(number(seconds)?),
        ["now"] => show_now(3),
        ["now", seconds] => show_now(number(seconds)?),
        ["overlay"] => show_overlay(15),
        ["overlay", seconds] => show_overlay(number(seconds)?),
        ["record", seconds, file] => record(number(seconds)?, file),
        ["findings", file] => show_findings(file),
        ["changes"] => show_changes(30),
        ["changes", days] => show_changes(number(days)?),
        ["startup"] => show_startup(),
        ["services"] => show_services(),
        ["stop", pid] => stop(number(pid)?, false),
        ["stop", pid, "--yes"] => stop(number(pid)?, true),
        _ => bail!("{USAGE}"),
    }
}

fn number<T: std::str::FromStr>(text: &str) -> Result<T> {
    text.parse().ok().with_context(|| format!("{text} isn't a number"))
}

fn show_skips(skips: &Skips) {
    let overall = 100.0 * skips.skipped as f64 / skips.fast.max(1) as f64;
    println!("{} skips after {} fast reports ({overall:.2}%).", skips.skipped, skips.fast);
    match skips.rate() {
        Some(rate) if skips.weak() => println!("Lately {:.2}%: a weak link.", rate * 100.0),
        Some(rate) => println!("Lately {:.2}%: fine.", rate * 100.0),
        None => println!("Too little fast movement to judge."),
    }
}

fn watch_mouse(seconds: u64, recording: Option<&str>) -> Result<()> {
    let mouse = mouse::watch()?;
    let mut file = recording.map(File::create_new).transpose()?.map(BufWriter::new);
    if let Some(file) = &mut file {
        writeln!(file, "us,mouse,dx,dy")?;
    }
    let mut mice: Vec<(usize, Skips)> = Vec::new();
    let start = Instant::now();
    for second in 0..seconds {
        let (mut reports, mut skipped) = (0, 0);
        let end = start + Duration::from_secs(second + 1);
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            let Ok(motion) = mouse.motions.recv_timeout(left) else { break };
            let index = mice.iter().position(|(device, _)| *device == motion.device);
            let index = index.unwrap_or_else(|| {
                mice.push((motion.device, Skips::default()));
                mice.len() - 1
            });
            let us = motion.at.saturating_duration_since(start).as_micros() as u64;
            if let Some(file) = &mut file {
                writeln!(file, "{us},{index},{},{}", motion.dx, motion.dy)?;
            }
            reports += 1;
            skipped += u32::from(mice[index].1.push(us, motion.dx, motion.dy));
        }
        if reports > 0 {
            println!("{second:>4} s  {reports:>4} reports  {skipped:>2} skips");
        }
    }
    if let Some(mut file) = file {
        file.flush()?;
    }
    for (device, skips) in &mice {
        println!("Mouse {}:", mouse::model(*device).as_deref().unwrap_or("unknown"));
        show_skips(skips);
    }
    if mice.is_empty() {
        println!("The mouse didn't move.");
    }
    Ok(())
}

fn replay(recording: &str) -> Result<()> {
    let mut mice: HashMap<u64, Skips> = HashMap::new();
    for line in BufReader::new(File::open(recording)?).lines().skip(1) {
        let line = line?;
        let fields: Vec<&str> = line.split(',').collect();
        let [us, mouse, dx, dy] = fields[..] else { bail!("not a recording: {line}") };
        mice.entry(number(mouse)?).or_default().push(number(us)?, number(dx)?, number(dy)?);
    }
    mice.values().for_each(show_skips);
    Ok(())
}

fn show_ports() -> Result<()> {
    println!("{:?}", ports::temporary()?);
    let names: HashMap<u32, String> =
        processes::sample()?.into_iter().map(|s| (s.id.pid, s.name)).collect();
    let mut ports: Vec<_> = ports::sample()?.into_iter().collect();
    let (tcp, udp) = ports.iter().fold((0, 0), |(t, u), (_, p)| (t + p.tcp, u + p.udp));
    println!("{tcp} TCP and {udp} UDP sockets");
    ports.sort_by_key(|(_, p)| std::cmp::Reverse(p.tcp + p.udp));
    for (pid, p) in ports.iter().take(12) {
        let name = if *pid == 0 { "(closing)" } else { names.get(pid).map_or("?", |n| n) };
        println!("{pid:>6}  {name:<24}  tcp {:>4}  udp {:>4}", p.tcp, p.udp);
    }
    Ok(())
}

fn show_busy(seconds: u64) -> Result<()> {
    let start = Instant::now();
    let before: HashMap<Id, i64> =
        processes::sample()?.into_iter().map(|s| (s.id, s.cpu)).collect();
    std::thread::sleep(Duration::from_secs(seconds));
    let running = processes::sample()?;
    // CPU time is in 100 ns units.
    let elapsed = start.elapsed().as_nanos() as f64 / 100.0;
    let mut used: Vec<_> = running
        .iter()
        .filter(|s| s.id.pid != 0)
        .filter_map(|s| Some(((s.cpu - before.get(&s.id)?) as f64 / elapsed, s)))
        .collect();
    used.sort_by(|(a, _), (b, _)| b.total_cmp(a));
    for (cores, s) in used.iter().take(12) {
        let app = busy::identify(s);
        println!("{:>6}  {cores:>5.2} cores  {:<32}  {}", s.id.pid, app.key, app.title);
    }
    let now = attention::sample();
    let front = running.iter().find(|s| Some(s.id.pid) == now.front);
    let front = front.map_or("nothing", |s| &s.name);
    println!("In front: {front}. Last input {} s ago.", now.idle_ms / 1000);
    Ok(())
}

fn show_now(seconds: u64) -> Result<()> {
    let mut meter = Meter::start()?;
    for _ in 0..seconds {
        std::thread::sleep(Duration::from_secs(1));
        let start = Instant::now();
        let now = meter.read()?;
        let read = start.elapsed();
        now.processes.iter().for_each(|p| drop(meter.app(&p.sample)));
        println!(
            "{:?}, {:?} to name the apps\n  {:?} {:?} {:?}\n  network {} KB/s in, {} KB/s out",
            read,
            start.elapsed() - read,
            now.cpu,
            now.memory,
            now.disk,
            now.received_kb,
            now.sent_kb,
        );
        if let Some(gpu) = now.gpu {
            println!("  gpu {:.3}", gpu.load);
        }
    }
    Ok(())
}

fn show_overlay(seconds: u64) -> Result<()> {
    // How many cycles a core has in a second, from keeping one busy.
    let (start, before) = (Instant::now(), process::own_cycles());
    while start.elapsed() < Duration::from_millis(200) {}
    let per_second = (process::own_cycles() - before) as f64 / start.elapsed().as_secs_f64();

    let overlay = Overlay::start(Corner::TopRight)?;
    std::thread::sleep(Duration::from_secs(3));
    let before = process::own_cycles();
    std::thread::sleep(Duration::from_secs(seconds));
    let used = (process::own_cycles() - before) as f64 / per_second / seconds as f64;
    let me = processes::sample()?.into_iter().find(|s| s.id.pid == std::process::id());
    let mb = me.map_or(0.0, |s| s.private_bytes as f64 / f64::from(1 << 20));
    println!("{:.3}% of one core, {mb:.1} MB", used * 100.0);
    drop(overlay);
    Ok(())
}

fn record(seconds: u64, file: &str) -> Result<()> {
    let recorder = Recorder::start()?;
    let mut writer = Writer::create(file.as_ref(), recorder.header())?;
    let (commands, receiver) = std::sync::mpsc::channel();
    commands.send(Command::Mark)?;
    recorder::run(recorder, &mut writer, &receiver, seconds * 1000, Vec::new, |_| {})?;
    show_findings(file)
}

fn show_findings(file: &str) -> Result<()> {
    for zone in findings::zones(&recording::read(file.as_ref())?) {
        println!("{} to {} s. {}", zone.from_ms / 1000, zone.to_ms / 1000, zone.summary);
        for f in &zone.findings {
            let sure = if f.likely { "Likely" } else { "Possible" };
            println!("  {sure}: {}. {} {}", f.title, f.evidence, f.next);
        }
        if zone.findings.is_empty() {
            println!("  Nothing stood out.");
        }
    }
    Ok(())
}

fn show_changes(days: u32) -> Result<()> {
    let start = Instant::now();
    let changes = changes::since(days);
    let took = start.elapsed();
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    for c in &changes {
        let days_ago = (now - c.at) as f64 / 86_400_000.0;
        let maker = c.maker.as_deref().unwrap_or_default();
        println!("{days_ago:>5.1} days ago  {:<14}  {}  {maker}", format!("{:?}", c.kind), c.title);
    }
    println!("{} in {took:?}", changes.len());
    Ok(())
}

fn show_startup() -> Result<()> {
    let start = Instant::now();
    let apps = startup::find(&processes::sample()?);
    let took = start.elapsed();
    for app in apps {
        let cost = app.cost.map_or_else(
            || "unknown".into(),
            |c| {
                let (minutes, mb) = (c.cpu_ms as f64 / 60_000.0, c.private_bytes >> 20);
                format!("{minutes:>6.1} min  {mb:>5} MB  {:>2} processes", c.processes)
            },
        );
        let on = if app.on { "on " } else { "off" };
        println!("{on}  {:<36}  {cost:<36}  {}", app.title, app.maker.unwrap_or_default());
    }
    println!("{took:?}");
    Ok(())
}

/// How long ago a process started, such as `3h 12m`.
fn age(id: Id) -> String {
    // From 1601, where Windows file times start, to 1970.
    const TO_UNIX_SECONDS: i64 = 11_644_473_600;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let minutes = (now - (id.created / 10_000_000 - TO_UNIX_SECONDS)).max(0) / 60;
    match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
        (0, 0, m) => format!("{m}m"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

fn describe(service: &services::Service) -> String {
    let what = services::label_of(service);
    let folder = process::working_folder(service.id);
    let folder = folder.map_or_else(|| "?".into(), |f| f.display().to_string());
    let ports: Vec<String> = service.listening.iter().map(|p| format!(":{p}")).collect();
    format!(
        "{:>6}  {:<12}  {:<22}  {:<12}  {:>7}  {:>5} MB  {:>2} more  {folder}",
        service.id.pid,
        service.name,
        what.unwrap_or_default(),
        ports.join(" "),
        age(service.id),
        service.private_bytes / 1_048_576,
        service.descendants.len(),
    )
}

fn show_services() -> Result<()> {
    let found = services::find(&processes::sample()?, &ports::sample()?, services::built_here);
    for service in &found {
        println!("{}", describe(service));
    }
    println!("{} services", found.len());
    Ok(())
}

fn stop(pid: u32, confirmed: bool) -> Result<()> {
    // Only what the list shows can be stopped.
    let found = services::find(&processes::sample()?, &ports::sample()?, services::built_here);
    let service = found.iter().find(|s| s.id.pid == pid);
    let service = service.with_context(|| format!("{pid} isn't a dev service"))?;
    println!("{}", describe(service));
    if !confirmed {
        println!("Add --yes to stop it and the {} it started.", service.descendants.len());
        return Ok(());
    }
    // The service first, so it can't restart the others.
    let mut stopped = 0;
    for &id in std::iter::once(&service.id).chain(&service.descendants) {
        match process::stop(id) {
            Ok(was_running) => stopped += u32::from(was_running),
            Err(e) => eprintln!("{e:#}"),
        }
    }
    println!("Stopped {stopped}.");
    Ok(())
}
