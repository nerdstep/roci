import { Tooltip, TooltipContent, TooltipTrigger } from '@nerdstep/medina/ui/tooltip'
import type { ReactElement } from 'react'

/** Says what a button is for, next to it, when it's pointed at or has the focus. */
export function Hint({
  title,
  about,
  warning,
  children,
}: {
  title: string
  about: string
  /** Something to look at there. */
  warning?: string
  /** The button. */
  children: ReactElement
}) {
  return (
    <Tooltip>
      <TooltipTrigger render={children} />
      <TooltipContent>
        <p className="font-medium">{title}</p>
        <p className="text-muted-foreground">{about}</p>
        {warning && <p className="mt-1 text-warning">{warning}</p>}
      </TooltipContent>
    </Tooltip>
  )
}
