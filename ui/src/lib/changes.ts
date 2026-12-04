import type { Change } from '@/api'

/** One line on the page. It can stand for several changes. */
export interface Line {
  at: number
  kind: Change['kind']
  title: string
  detail: string | null
  /** Most likely to affect the whole PC. */
  important: boolean
}

export interface Day {
  /** Midnight, in local time. */
  at: number
  /** The newest first. */
  lines: Line[]
}

const IMPORTANT = new Set<Change['kind']>(['windows', 'driver', 'failure'])

const dayOf = (at: number) => new Date(at).setHours(0, 0, 0, 0)

/** `Microsoft Corporation` and `Microsoft` are the same maker. */
const makerOf = (c: Change) => c.maker?.trim().toLowerCase().split(/[\s,]/)[0]

/**
 * Puts together what belongs together: what one maker installed on one day, and all the times
 * that an app crashed. `formatDay` is for the last of those.
 */
export function daysOf(changes: Change[], formatDay: (at: number) => string): Day[] {
  const groups = new Map<string, Change[]>()
  changes.forEach((c, index) => {
    const group = groups.get(keyOf(c, index))
    if (group) group.push(c)
    else groups.set(keyOf(c, index), [c])
  })
  const lines = [...groups.values()].map((group) => lineOf(group, formatDay))
  const days = new Map<number, Line[]>()
  for (const line of lines.toSorted((a, b) => b.at - a.at)) {
    const day = dayOf(line.at)
    days.set(day, [...(days.get(day) ?? []), line])
  }
  return [...days].map(([at, of]) => ({ at, lines: of }))
}

function keyOf(c: Change, index: number): string {
  const maker = makerOf(c)
  if ((c.kind === 'program' || c.kind === 'driver') && maker) return `${dayOf(c.at)} ${maker}`
  if (c.kind === 'crash' || c.kind === 'freeze') return `${c.kind} ${c.title}`
  return String(index)
}

function lineOf(group: Change[], formatDay: (at: number) => string): Line {
  const byTime = group.toSorted((a, b) => a.at - b.at)
  const [first, last] = [byTime[0], byTime.at(-1)!]
  if (first.kind === 'crash' || first.kind === 'freeze') {
    const { kind } = first
    const until = dayOf(last.at) === dayOf(first.at) ? '' : `, the last on ${formatDay(last.at)}`
    // At the first time, to show what came before it.
    return {
      at: first.at,
      kind,
      title: `${first.title} ${kind === 'crash' ? 'crashed' : 'stopped responding'}`,
      detail: group.length > 1 ? `${group.length} times${until}` : null,
      important: false,
    }
  }
  // A driver matters more than what came along with it.
  const lead = group.find((c) => c.kind === 'driver') ?? last
  const others = group.filter((c) => c !== lead).map((c) => c.title)
  return {
    at: last.at,
    kind: lead.kind,
    title: lead.title,
    detail: others.length ? `With ${others.join(', ')}` : lead.detail,
    important: IMPORTANT.has(lead.kind),
  }
}
