import { useCallback, useEffect, useState } from 'react'

const REFRESH_MS = 3000

/**
 * Keeps a reading up to date while the window is open and not hidden. `read` has to stay
 * the same function between renders.
 */
export function usePoll<T>(read: () => Promise<T>) {
  const [value, setValue] = useState<T | null>(null)
  /** When it was read (ms). */
  const [at, setAt] = useState(0)
  const [error, setError] = useState<string | null>(null)

  const refresh = useCallback(
    () =>
      read().then(
        (next) => {
          setValue(next)
          setAt(Date.now())
          setError(null)
        },
        (e: unknown) => setError(String(e)),
      ),
    [read],
  )

  useEffect(() => {
    void refresh()
    const timer = setInterval(() => {
      if (!document.hidden) void refresh()
    }, REFRESH_MS)
    return () => clearInterval(timer)
  }, [refresh])

  return { value, at, error, refresh }
}
