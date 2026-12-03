import { Busy } from './components/Busy'
import { Services } from './components/Services'
import { Settings } from './components/Settings'

export function App() {
  return (
    <main className="flex h-full flex-col gap-7 overflow-y-auto p-5">
      <Settings />
      <Busy />
      <Services />
    </main>
  )
}
