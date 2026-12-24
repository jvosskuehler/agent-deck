import type { Helper, Worker } from '../types'

export const BLUE = '#6f9fd8'
export const AMBER = '#e8813f'
export const GREY = '#8e8a84'

const SILENT = 600
const FAILED_FOR = 12 * 3600
// So lange hat das Deck, einen verlorenen Arbeiter nach dem Neustart selbst fortzusetzen.
const LOST_GRACE = 300
export const GAP = 3

export type Part = { text: string; color?: string; bold?: boolean }
export type Row = { key: string; mark: Part; name: string; doing: Part; time: string; agentId?: string }

export const parse = (raw: string): Worker | null => {
  try {
    const v = JSON.parse(raw)
    if (typeof v?.name !== 'string' || typeof v.phase !== 'string') return null
    const num = (x: unknown) => (typeof x === 'number' ? x : 0)
    const str = (x: unknown) => (typeof x === 'string' ? x : '')
    return {
      name: v.name,
      phase: v.phase,
      doing: str(v.doing),
      startedAt: num(v.started_at),
      endedAt: num(v.ended_at),
      lastEventAt: num(v.last_event_at),
      waitUntil: num(v.wait_until),
      session: str(v.owner?.session),
      shell: str(v.owner?.shell),
      isLost: v.lost === true,
      error: str(v.error),
    }
  } catch {
    return null
  }
}

export const isMine = (w: Worker, session: string, shell: string) =>
  (w.session !== '' && w.session === session) || (w.shell !== '' && w.shell === shell)

const ending = (w: Worker) => `${w.name}@${w.endedAt}`

/** Abgebrochene, von denen der Chat noch nichts weiß; `told` = schon gemeldete ([`ending`]). */
export const news = (all: Worker[], told: readonly string[], now: number, exe: string) => {
  const failed = all.filter(w => w.phase === 'failed' && now - w.endedAt < FAILED_FOR && (!w.isLost || now - w.endedAt > LOST_GRACE))
  const fresh = failed.filter(w => !told.includes(ending(w)))
  const lines = fresh.map(w => `- ${w.name}: ${w.error || 'Grund unbekannt'} (fortsetzen: "${exe}" resume ${w.name})`)
  return {
    text: fresh.length ? `Das Agent Deck meldet: Diese Arbeiter dieses Chats sind abgebrochen, bevor sie fertig waren. Prüfe, ob sie noch gebraucht werden, und setze sie dann fort.\n${lines.join('\n')}` : '',
    told: failed.map(ending),
  }
}

export const phrase = (tool: string, path: string) => {
  const file = path.split(/[\\/]/).pop()
  if (tool === 'Read') return `liest ${file || 'eine Datei'}`
  if (tool === 'Edit' || tool === 'Write' || tool === 'NotebookEdit') return `schreibt ${file || 'eine Datei'}`
  if (tool === 'Grep' || tool === 'Glob') return 'sucht im Code'
  if (tool === 'Bash' || tool === 'PowerShell') return 'führt einen Befehl aus'
  if (tool === 'Agent') return 'startet einen Subagent'
  if (tool === 'WebSearch' || tool === 'WebFetch') return 'sucht im Web'
  return `nutzt ${tool.split('__').pop()}`
}

export const span = (seconds: number) => {
  const m = Math.max(0, Math.floor(seconds / 60))
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, '0')}`
}

const clock = (at: number) => {
  const d = new Date(at * 1000)
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
}

const sorted = (all: Worker[]) => ({
  run: all.filter(w => w.phase === 'running' || w.phase === 'starting').sort((a, b) => a.startedAt - b.startedAt),
  wait: all.filter(w => w.phase === 'waiting' || w.phase === 'queued'),
})

/** Die eine Zeile, vom Ende her gekürzt, bis sie in `columns` passt; leer = nichts zu zeigen. */
export const summary = (all: Worker[], helpers: Helper[], columns: number): Part[] => {
  const { run, wait } = sorted(all)
  const live = run.length + wait.length
  const parts: Part[] = []
  if (live) parts.push({ text: `● ${live} Arbeiter`, color: run.length ? BLUE : GREY, bold: true })
  if (helpers.length) parts.push({ text: `● ${helpers.length} ${helpers.length === 1 ? 'Subagent' : 'Subagents'}`, color: BLUE, bold: true })
  const width = () => parts.reduce((sum, p) => sum + p.text.length + GAP, 0)
  while (parts.length > 1 && width() > columns) parts.pop()
  return parts
}

export const rows = (all: Worker[], helpers: Helper[], now: number): Row[] => {
  const { run, wait } = sorted(all)
  const row = (w: Worker, mark: Part, doing: Part, time: string): Row => ({ key: `a-${w.name}`, mark, name: w.name, doing, time })
  return [
    ...run.map(w => {
      const quiet = w.lastEventAt > 0 ? now - w.lastEventAt : 0
      const isSilent = quiet > SILENT
      const doing = isSilent ? { text: `still seit ${span(quiet)}`, color: AMBER } : { text: w.doing || 'arbeitet', color: GREY }
      return row(w, { text: '●', color: isSilent ? AMBER : BLUE }, doing, span(now - w.startedAt))
    }),
    ...helpers.map(h => ({ key: `s-${h.id}`, mark: { text: '◆', color: BLUE }, name: h.title, agentId: h.id, doing: { text: h.doing || 'arbeitet', color: GREY }, time: span(now - h.startedAt) })),
    ...wait.map(w => row(w, { text: '○', color: GREY }, { text: w.waitUntil > now ? `wartet bis ${clock(w.waitUntil)}` : 'wartet auf einen Platz', color: GREY }, '')),
  ]
}
