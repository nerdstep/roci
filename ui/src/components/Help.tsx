import { Button } from '@nerdstep/medina/ui/button'
import { Spinner } from '@nerdstep/medina/ui/spinner'
import { FileText } from 'lucide-react'
import { useState } from 'react'

import { api, type Report } from '@/api'
import { Problem } from '@/components/Problem'

/** Makes a report to send to someone who helps with the PC. */
export function Help() {
  const [problem, setProblem] = useState('')
  const [creating, setCreating] = useState(false)
  const [report, setReport] = useState<Report | null>(null)
  const [failed, setFailed] = useState<string | null>(null)

  const run = async (act: () => Promise<void>) => {
    setFailed(null)
    try {
      await act()
    } catch (e) {
      setFailed(String(e))
    }
  }

  const create = async () => {
    setCreating(true)
    setReport(null)
    await run(async () => setReport(await api.createReport(problem)))
    setCreating(false)
  }

  return (
    <section className="flex max-w-2xl flex-col gap-4 text-sm">
      <p className="text-muted-foreground">
        Make a report about this PC, and send it to someone who can help, or give it to an AI
        assistant. ROCI never sends it anywhere itself.
      </p>
      <Problem>{failed}</Problem>
      <label className="flex flex-col gap-2 font-medium">
        What’s wrong?
        <textarea
          className="min-h-28 rounded-lg border bg-card p-3 font-normal outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50"
          placeholder="For example: everything is slow after I turn it on, and it started last week."
          value={problem}
          onChange={(e) => setProblem(e.target.value)}
        />
      </label>
      <div className="flex items-center gap-3">
        <Button className="h-10 px-4" disabled={creating} onClick={() => void create()}>
          {creating ? <Spinner /> : <FileText />}
          {creating ? 'Looking at your PC…' : 'Create report'}
        </Button>
        {creating && <span className="text-muted-foreground">This takes about 15 seconds.</span>}
      </div>
      {report && (
        <div className="flex flex-col items-start gap-3 rounded-xl border bg-card p-4">
          <div>
            <p className="font-medium">Your report is ready</p>
            <p className="text-muted-foreground">
              It’s on your {report.folder} as “{report.name}”. Read it first, then attach it to an
              email or a message.
            </p>
          </div>
          <div className="flex flex-wrap gap-2">
            <Button variant="outline" onClick={() => void run(api.showReport)}>
              Show the file
            </Button>
            <Button variant="outline" onClick={() => void run(api.openReport)}>
              Read it again
            </Button>
          </div>
        </div>
      )}
      <div className="flex flex-col gap-1 text-muted-foreground">
        <p>
          <span className="text-foreground">In it:</span> the kind of PC, how busy it is, which
          programs run, start and were installed, crashes, and what ROCI noticed.
        </p>
        <p>
          <span className="text-foreground">Not in it:</span> your name, files, passwords, websites,
          network names or serial numbers.
        </p>
      </div>
    </section>
  )
}
