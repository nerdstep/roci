import { ColorSchemeMenu } from '@nerdstep/medina/shell/color-scheme-menu'
import {
  AutoUpdateItem,
  CheckForUpdatesItem,
  StartAtLoginItem,
} from '@nerdstep/medina/shell/settings-items'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from '@nerdstep/medina/ui/dropdown-menu'
import { getVersion } from '@tauri-apps/api/app'
import { Settings } from 'lucide-react'
import { useState } from 'react'

import { api, type Corner } from '@/api'
import { Hint } from '@/components/Hint'

const OVERLAY: { value: Corner | 'off'; label: string }[] = [
  { value: 'off', label: 'Off' },
  { value: 'top_left', label: 'Top left' },
  { value: 'top_right', label: 'Top right' },
  { value: 'bottom_left', label: 'Bottom left' },
  { value: 'bottom_right', label: 'Bottom right' },
]

/** ROCI's own settings. */
export function SettingsMenu({
  className,
  run,
  onUpdate,
}: {
  /** For the button that opens it. */
  className: string
  /** Does something, and shows what went wrong if it fails. */
  run: (act: () => Promise<void>) => Promise<void>
  /** There may be an update now. */
  onUpdate: () => Promise<void>
}) {
  const [startsAtLogin, setStartsAtLogin] = useState<boolean | null>(null)
  const [autoUpdates, setAutoUpdates] = useState<boolean | null>(null)
  const [overlay, setOverlay] = useState<Corner | 'off'>('off')
  const [version, setVersion] = useState('')

  // Each time it opens, since the tray menu or Windows may have changed it.
  const load = async () => {
    setStartsAtLogin(await api.startsAtLogin())
    setAutoUpdates((await api.getUpdates()).auto)
    setOverlay((await api.getOverlay()) ?? 'off')
    setVersion(await getVersion())
  }

  // Undefined if it failed, which `run` shows.
  const checkNow = async () => {
    let found: boolean | undefined
    await run(async () => {
      found = Boolean(await api.checkForUpdates())
    })
    void onUpdate()
    return found
  }

  return (
    <DropdownMenu onOpenChange={(open) => open && void run(load)}>
      <Hint
        title="Settings"
        about="Start at login, a small overlay on your desktop, the theme, updates, and quitting ROCI."
      >
        <DropdownMenuTrigger className={className}>
          <Settings className="size-5 shrink-0" />
          <span className="sr-only wide:not-sr-only">Settings</span>
        </DropdownMenuTrigger>
      </Hint>
      <DropdownMenuContent side="top" className="w-52">
        <StartAtLoginItem
          checked={startsAtLogin}
          onChange={(on) => void run(async () => setStartsAtLogin(await api.setStartsAtLogin(on)))}
        />
        <DropdownMenuSub>
          <DropdownMenuSubTrigger>Desktop overlay</DropdownMenuSubTrigger>
          <DropdownMenuSubContent className="w-40">
            <DropdownMenuRadioGroup
              value={overlay}
              onValueChange={(value: Corner | 'off') =>
                void run(async () => {
                  await api.setOverlay(value === 'off' ? null : value)
                  setOverlay(value)
                })
              }
            >
              {OVERLAY.map((o) => (
                <DropdownMenuRadioItem key={o.value} value={o.value}>
                  {o.label}
                </DropdownMenuRadioItem>
              ))}
            </DropdownMenuRadioGroup>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
        <ColorSchemeMenu />
        {autoUpdates !== null && (
          <>
            <AutoUpdateItem
              checked={autoUpdates}
              onChange={(on) =>
                void run(async () => {
                  await api.setAutoUpdates(on)
                  setAutoUpdates(on)
                })
              }
            />
            <CheckForUpdatesItem onCheck={checkNow} />
          </>
        )}
        <DropdownMenuSeparator />
        <DropdownMenuItem onClick={() => void run(api.quit)}>
          Quit ROCI
          <span className="ml-auto text-xs text-muted-foreground">{version}</span>
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
