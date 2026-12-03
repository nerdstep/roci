import { useCallback, useRef } from 'react'

import { api, type Monitor } from '@/api'
import { usePoll } from '@/lib/poll'

/** Seconds to remember. */
export const HISTORY = 60
const EVERY_MS = 1000
/** After a longer break, such as a minimized window, the line would lie. */
const MAX_BREAK_MS = 5000

export interface Live {
  now: Monitor
  /** The last minute, the newest last. */
  history: Monitor[]
}

/** What the PC is doing, once a second, with the last minute of it. */
export function useMonitor() {
  const history = useRef<{ at: number; values: Monitor[] }>({ at: 0, values: [] })
  const read = useCallback(async (): Promise<Live> => {
    const now = await api.readMonitor()
    const at = Date.now()
    const before = at - history.current.at > MAX_BREAK_MS ? [] : history.current.values
    const values = [...before, now].slice(-HISTORY)
    history.current = { at, values }
    return { now, history: values }
  }, [])
  return usePoll(read, EVERY_MS)
}
