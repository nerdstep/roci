import { ColorSchemeMenu } from '@nerdstep/medina/shell/color-scheme-menu'
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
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

const CHECK_LABEL = {
  idle: 'Check for updates',
  checking: 'Checking…',
  current: 'Up to date',
  ready: 'Update ready',
}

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
  const [check, setCheck] = useState<keyof typeof CHECK_LABEL>('idle')
  const [version, setVersion] = useState('')

  // Each time it opens, since the tray menu or Windows may have changed it.
  const load = async () => {
    setCheck('idle')
    setStartsAtLogin(await api.startsAtLogin())
    setAutoUpdates((await api.getUpdates()).auto)
    setOverlay((await api.getOverlay()) ?? 'off')
    setVersion(await getVersion())
  }

  // The menu stays open to show the result.
  const checkNow = async () => {
    setCheck('checking')
    let result: keyof typeof CHECK_LABEL = 'idle'
    await run(async () => {
      result = (await api.checkForUpdates()) ? 'ready' : 'current'
    })
    setCheck(result)
    await onUpdate()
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
        <DropdownMenuCheckboxItem
          checked={startsAtLogin ?? false}
          disabled={startsAtLogin === null}
          onCheckedChange={(on) =>
            void run(async () => setStartsAtLogin(await api.setStartsAtLogin(on)))
          }
        >
          Start at login
        </DropdownMenuCheckboxItem>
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
            <DropdownMenuCheckboxItem
              checked={autoUpdates}
              onCheckedChange={(on) =>
                void run(async () => {
                  await api.setAutoUpdates(on)
                  setAutoUpdates(on)
                })
              }
            >
              Update automatically
            </DropdownMenuCheckboxItem>
            <DropdownMenuItem
              closeOnClick={false}
              disabled={check !== 'idle'}
              onClick={() => void checkNow()}
            >
              {CHECK_LABEL[check]}
            </DropdownMenuItem>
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
