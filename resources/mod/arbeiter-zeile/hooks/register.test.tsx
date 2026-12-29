import { expect, test } from 'claude-code/testing'
import type { Register } from 'claude-code'

import { move, parse, rows, summary } from './lines'

const PROPS = { isDraft: false, isWorking: false, hint: '' }
const record = (name: string, phase: string, owner: unknown) =>
  JSON.stringify({ name, phase, owner, doing: 'liest a.rs', started_at: 1000, ended_at: phase === 'failed' ? 4000 : null, last_event_at: 4500, wait_until: null })

const answers = (on: Parameters<Register>[0], files: Record<string, string>, server = '') => {
  const env: Record<string, string> = { AGENT_DECK_SHELL: '7.99', LOCALAPPDATA: 'C:\\L', ...(server ? { AGENT_DECK_WORKER_HOME: server } : {}) }
  on('env.get', (_, e) => ({ value: env[e.name] }))
  on('session.id', () => ({ value: 's1' }))
  const looked: string[] = []
  on('fs.exists', (_, e) => {
    looked.push(e.path)
    return { value: true }
  })
  on('fs.list', () => ({ value: [...Object.keys(files), 'nach-sitzung.spec.json'].map(name => ({ name, kind: 'file' as const, size: 1, mtimeMs: 1, isLink: false })) }))
  on('fs.read', (_, e) => ({ value: files[e.path.split(/[\\/]/).pop()!]! }))
  on('clock.now', () => ({ value: 4600 * 1000 }))
  let told: unknown
  on('store.get', () => ({ value: told }))
  on('store.set', (_, e) => {
    told = e.value
    return { value: undefined }
  })
  on('clock.every', () => ({ value: undefined }))
  on('agent.list', () => ({ value: [] }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  return looked
}

test('hinter dem Hinweis steht die Anzahl der eigenen Arbeiter, ein Abbruch wird einmal gemeldet', async ($, on) => {
  const files: Record<string, string> = {
    'nach-sitzung.json': record('nach-sitzung', 'running', { session: 's1', shell: null }),
    'nach-fenster.json': record('nach-fenster', 'running', { session: 'alt', shell: '7.99' }),
    'kaputt.json': record('kaputt', 'failed', { session: 's1', shell: null }),
    'erledigt.json': record('erledigt', 'done', { session: 's1', shell: null }),
    'pause.json': record('pause', 'waiting', { session: 's1', shell: null }),
    'fremd.json': record('fremd', 'running', { session: 's2', shell: '8.11' }),
    'ohne.json': record('ohne', 'running', undefined),
  }
  answers(on, files)
  const said: string[] = []
  on('prompt.submit', (_, e) => {
    said.push(e.text)
    return { text: e.text }
  })
  on('ui.render', { component: 'PromptHint' }, ($, e) => {
    const { Text } = $.ui.resolve(e)
    return <Text>{`hinweis ${e.props.tail ?? ''}`}</Text>
  })
  await $.session.start({ cwd: '/', surface: 'terminal', isInteractive: true })
  const ui = await $.ui.mount({ plugin: 'arbeiter-zeile', component: 'PromptHint', surface: 'terminal', props: PROPS })
  expect(JSON.stringify(await ui.drawn())).toContain('hinweis 3 Arbeiter ↓')
  expect(said).toHaveLength(1)
  expect(said[0]).toContain('claude-agent-deck\\bin\\deck-worker.exe" resume kaputt')
  expect(said[0]).not.toContain('fremd')
  await ui.unmount()
})

test('die Liste nennt laufende Arbeiter, Subagents und wartende, in dieser Reihenfolge', () => {
  const all = [record('pause', 'waiting', undefined), record('lauf', 'running', undefined), record('fertig', 'done', undefined)].map(r => parse(r)!)
  const subs = [{ id: 'x', title: 'Suche', doing: '', startedAt: 4000 }]
  const list = rows(all, subs, 4600)
  expect(list.map(r => r.name)).toEqual(['lauf', 'Suche', 'pause'])
  expect(list.map(r => r.doing.text)).toEqual(['liest a.rs', 'arbeitet', 'wartet auf einen Platz'])
  expect(summary(all, subs)).toBe('2 Arbeiter · 1 Subagent')
  expect(summary([], [])).toBe('')
})

test('ein Lauf ohne Fenster zeigt und meldet nichts', async ($, on) => {
  answers(on, { 'kaputt.json': record('kaputt', 'failed', { session: 's1', shell: null }) })
  const said: string[] = []
  on('prompt.submit', (_, e) => {
    said.push(e.text)
    return { text: e.text }
  })
  await $.session.start({ cwd: '/', surface: 'terminal', isInteractive: false })
  expect(said).toHaveLength(0)
})

test('auf dem Server liest sie den Ordner des Decks und nennt den Befehl aus dem PATH', async ($, on) => {
  const looked = answers(on, { 'w1.json': record('w1', 'running', { session: 'alt', shell: '7.99' }), 'w2.json': record('w2', 'failed', { session: 's1', shell: null }) }, '/home/u/.local/share/agent-deck/workers/d1')
  const said: string[] = []
  on('prompt.submit', (_, e) => {
    said.push(e.text)
    return { text: e.text }
  })
  on('ui.render', { component: 'PromptHint' }, ($, e) => {
    const { Text } = $.ui.resolve(e)
    return <Text>{`hinweis ${e.props.tail ?? ''}`}</Text>
  })
  await $.session.start({ cwd: '/', surface: 'terminal', isInteractive: true })
  const ui = await $.ui.mount({ plugin: 'arbeiter-zeile', component: 'PromptHint', surface: 'terminal', props: PROPS })
  expect(JSON.stringify(await ui.drawn())).toContain('1 Arbeiter')
  expect(looked[0]!.replaceAll('\\', '/')).toEndWith('/home/u/.local/share/agent-deck/workers/d1/workers')
  expect(said[0]).toContain('"deck-worker" resume w2')
})

test('↓ klappt auf und geht durch die Subagents, Enter öffnet einen, ↑ führt zurück und klappt zu', () => {
  const subs = ['a', 'b']
  expect(move('up', false, '', subs)).toBeNull()
  expect(move('return', false, '', subs)).toBeNull()
  expect(move('down', false, '', subs)).toEqual({ isOpen: true, picked: '' })
  expect(move('return', true, '', subs)).toBeNull()
  expect(move('down', true, '', subs)).toEqual({ isOpen: true, picked: 'a' })
  expect(move('down', true, 'b', subs)).toBeNull()
  expect(move('return', true, 'b', subs)).toEqual({ isOpen: false, picked: '', view: 'b' })
  expect(move('up', true, 'b', subs)).toEqual({ isOpen: true, picked: 'a' })
  expect(move('up', true, 'a', subs)).toEqual({ isOpen: true, picked: '' })
  expect(move('up', true, '', subs)).toEqual({ isOpen: false, picked: '' })
  expect(move('down', true, 'beendet', [])).toBeNull()
})

test('nur bei offenem Subagent steht über der Eingabe der Weg zurück, er zeigt den Hauptchat', async ($, on) => {
  const shown: unknown[] = []
  on('ui.view', (_, e) => {
    shown.push(e.agentId)
    return { value: {} }
  })
  on('ui.render', { component: 'AbovePrompt' }, ($, e) => {
    const { Text } = $.ui.resolve(e)
    return <Text>band</Text>
  })
  const props = { hasSurvey: false, isCollapsed: false, isWorking: false, maxRows: 10, bodyColumns: 100, scroll: { offset: 0, bodyRows: 10 } }
  const band = { plugin: 'arbeiter-zeile', component: 'AbovePrompt', surface: 'terminal' } as const
  const main = await $.ui.mount({ ...band, props: { ...props, view: {} } })
  expect(JSON.stringify(await main.drawn())).not.toContain('Hauptchat')
  await main.unmount()
  const sub = await $.ui.mount({ ...band, props: { ...props, view: { agentId: 'a' } } })
  expect(JSON.stringify(await sub.drawn())).toContain('band')
  await sub.press({ key: 'hauptchat' })
  expect(shown).toEqual([undefined])
  await sub.unmount()
})
