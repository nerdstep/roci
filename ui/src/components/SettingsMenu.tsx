import { getVersion } from '@tauri-apps/api/app'
import { Settings } from 'lucide-react'
import { useState } from 'react'

import { api } from '@/api'
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'

/** ROCI's own settings. The tray menu has them too. */
export function SettingsMenu({
  className,
  run,
}: {
  /** For the button that opens it. */
  className: string
  /** Does something, and shows what went wrong if it fails. */
  run: (act: () => Promise<void>) => Promise<void>
}) {
  const [startsAtLogin, setStartsAtLogin] = useState<boolean | null>(null)
  const [version, setVersion] = useState('')

  // Each time it opens, since the tray menu or Windows may have changed it.
  const load = async () => {
    setStartsAtLogin(await api.startsAtLogin())
    setVersion(await getVersion())
  }

  return (
    <DropdownMenu onOpenChange={(open) => open && void run(load)}>
      <DropdownMenuTrigger className={className} title="Settings">
        <Settings className="size-5 shrink-0" />
        <span className="sr-only wide:not-sr-only">Settings</span>
      </DropdownMenuTrigger>
      <DropdownMenuContent side="top" className="w-52">
        <DropdownMenuCheckboxItem
          checked={startsAtLogin ?? false}
          disabled={startsAtLogin === null}
          onCheckedChange={(on) =>
            void run(async () => setStartsAtLogin(await api.setStartsAtLogin(on)))
          }
        >
          Start at login
        </DropdownMenuCheckboxItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem onClick={() => void run(api.quit)}>
          Quit ROCI
          <span className="ml-auto text-xs text-muted-foreground">{version}</span>
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
