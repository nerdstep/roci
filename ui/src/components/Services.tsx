import { useState } from 'react'

import { api, type Service } from '@/api'
import { Problem } from '@/components/Problem'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from '@/components/ui/empty'
import { formatAge, formatMemory, shortPath } from '@/lib/format'
import { usePoll } from '@/lib/poll'

const nameOf = (s: Service) => s.label ?? s.runtime

/** The running dev servers and tools, kept up to date while the window is open. */
export function Services() {
  const { value: services, at: now, error, refresh } = usePoll(api.listServices)
  const [failed, setFailed] = useState<string | null>(null)
  const [stopping, setStopping] = useState<Service | null>(null)

  const stop = async (service: Service) => {
    setStopping(null)
    setFailed(null)
    try {
      await api.stopService(service.id)
    } catch (e) {
      setFailed(`Couldn’t stop ${nameOf(service)}: ${String(e)}`)
    }
    await refresh()
  }

  const servers = services?.filter((s) => s.listening.length > 0) ?? []
  const tools = services?.filter((s) => s.listening.length === 0) ?? []

  return (
    <section className="flex flex-col gap-3">
      <h2 className="text-lg font-medium">Services</h2>
      <Problem>{failed ?? error}</Problem>
      {services?.length === 0 && (
        <Empty>
          <EmptyHeader>
            <EmptyTitle>Nothing running</EmptyTitle>
            <EmptyDescription>
              Dev servers and tools show up here, whoever started them.
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      )}
      <Group title="Servers" services={servers} now={now} onStop={setStopping} />
      <Group title="Background tools" services={tools} now={now} onStop={setStopping} />
      <StopDialog service={stopping} onCancel={() => setStopping(null)} onStop={stop} />
    </section>
  )
}

function Group({
  title,
  services,
  now,
  onStop,
}: {
  title: string
  services: Service[]
  now: number
  onStop: (service: Service) => void
}) {
  if (services.length === 0) return null
  return (
    <div className="flex flex-col gap-2">
      <h3 className="text-sm text-muted-foreground">
        {title} ({services.length})
      </h3>
      <ul className="divide-y rounded-xl border bg-card">
        {services.map((s) => (
          <Row key={s.id} service={s} now={now} onStop={onStop} />
        ))}
      </ul>
    </div>
  )
}

function Row({
  service: s,
  now,
  onStop,
}: {
  service: Service
  now: number
  onStop: (service: Service) => void
}) {
  return (
    <li className="flex items-center gap-4 px-4 py-2.5 text-sm">
      <div className="min-w-0 flex-1">
        <p className="flex items-baseline gap-2">
          <span className="truncate font-medium">{nameOf(s)}</span>
          {s.listening.map((port) => (
            <span key={port} className="font-mono text-xs text-primary">
              :{port}
            </span>
          ))}
        </p>
        <p className="truncate text-xs text-muted-foreground" title={s.folder ?? undefined}>
          {s.runtime} {s.pid}
          {s.folder && ` · ${shortPath(s.folder)}`}
        </p>
      </div>
      <span className="w-16 text-right text-muted-foreground tabular-nums">
        {formatAge(now - s.started)}
      </span>
      <span className="w-16 text-right text-muted-foreground tabular-nums">
        {formatMemory(s.private_bytes)}
      </span>
      <Button
        variant="outline"
        size="sm"
        aria-label={`Stop ${nameOf(s)}`}
        onClick={() => onStop(s)}
      >
        Stop
      </Button>
    </li>
  )
}

function StopDialog({
  service,
  onCancel,
  onStop,
}: {
  service: Service | null
  onCancel: () => void
  onStop: (service: Service) => Promise<void>
}) {
  if (!service) return null
  const { descendants } = service
  return (
    <AlertDialog open onOpenChange={(open) => !open && onCancel()}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>Stop {nameOf(service)}?</AlertDialogTitle>
          <AlertDialogDescription>
            {descendants > 0 &&
              `This also stops ${descendants === 1 ? 'a process' : `${descendants} processes`} it started. `}
            It ends right away, so anything it hasn’t saved is lost.
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>Cancel</AlertDialogCancel>
          <AlertDialogAction variant="destructive" onClick={() => void onStop(service)}>
            Stop
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}
