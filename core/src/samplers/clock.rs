//! How fast the CPU runs.

use anyhow::{Context, Result};

use super::counters::{Counter, Counters};

pub struct Clock {
    counters: Counters,
    /// The speed it's sold with, in MHz.
    base: Counter,
    /// What it runs at, in percent of that. Over 100 while it boosts.
    performance: Counter,
}

impl Clock {
    /// Starts measuring. The first sample covers the time from here.
    pub fn open() -> Result<Self> {
        let mut counters = Counters::open()?;
        let base = counters.add(r"\Processor Information(_Total)\Processor Frequency")?;
        let performance =
            counters.add(r"\Processor Information(_Total)\% Processor Performance")?;
        counters.collect()?;
        Ok(Self { counters, base, performance })
    }

    /// The average over all cores since the last one, in MHz. The same as in Task Manager.
    pub fn sample(&mut self) -> Result<u32> {
        self.counters.collect()?;
        let mut read = |counter| {
            let values = self.counters.values(counter)?;
            values.first().map(|(_, value)| *value).context("there's no clock speed")
        };
        Ok((read(self.base)? * read(self.performance)? / 100.0) as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_cpu_has_a_speed() {
        let mut clock = Clock::open().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let mhz = clock.sample().unwrap();
        assert!((100..10_000).contains(&mhz), "{mhz} MHz");
    }
}
