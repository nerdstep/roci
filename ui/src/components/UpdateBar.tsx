import { Button } from '@nerdstep/medina/ui/button'
import { useState } from 'react'

import { api } from '@/api'
import { Spinner } from '@/components/ui/spinner'

/** A downloaded update, above every page until the person installs it. */
export function UpdateBar({
  version,
  run,
}: {
  version: string
  /** Does something, and shows what went wrong if it fails. */
  run: (act: () => Promise<void>) => Promise<void>
}) {
  const [updating, setUpdating] = useState(false)

  const update = async () => {
    setUpdating(true)
    // If it works, ROCI closes and comes back as the new version.
    await run(api.installUpdate)
    setUpdating(false)
  }

  return (
    <output className="flex items-center gap-3 border-b bg-card px-5 py-2 text-sm">
      <span className="flex-1">
        ROCI {version} is ready. Updating takes a few seconds.{' '}
        <Button variant="link" className="h-auto p-0" onClick={() => void run(api.openRelease)}>
          What’s new
        </Button>
      </span>
      <Button size="sm" disabled={updating} onClick={() => void update()}>
        {updating && <Spinner />}
        {updating ? 'Updating…' : 'Update now'}
      </Button>
    </output>
  )
}
