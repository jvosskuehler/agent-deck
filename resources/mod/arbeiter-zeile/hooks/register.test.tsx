import { expect, test } from 'claude-code/testing'
import type { Register } from 'claude-code'

const PROPS = { isDraft: false, isWorking: false, hint: '' }
const record = (name: string, phase: string, owner: unknown) =>
  JSON.stringify({ name, phase, owner, doing: 'liest a.rs', started_at: 1000, ended_at: phase === 'failed' ? 4000 : null, last_event_at: 4500, wait_until: null })

const answers = (on: Parameters<Register>[0], files: Record<string, string>) => {
  on('env.get', (_, e) => ({ value: e.name === 'AGENT_DECK_SHELL' ? '7.99' : 'C:\\L' }))
  on('session.id', () => ({ value: 's1' }))
  on('fs.exists', () => ({ value: true }))
  on('fs.list', () => ({ value: [...Object.keys(files), 'nach-sitzung.spec.json'].map(name => ({ name, kind: 'file' as const, size: 1, mtimeMs: 1, isLink: false })) }))
  on('fs.read', (_, e) => ({ value: files[e.path.split('\\').pop()!]! }))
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
}

test('eine Zeile mit den eigenen Arbeitern, ein Klick klappt die Liste auf', async ($, on) => {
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
    return <Text>hinweis</Text>
  })
  await $.session.start({ cwd: '/', surface: 'terminal', isInteractive: true })
  const ui = await $.ui.mount({ plugin: 'arbeiter-zeile', component: 'PromptHint', surface: 'terminal', props: PROPS })
  const text = async () => JSON.stringify(await ui.drawn())
  expect(await text()).toContain('3 Arbeiter')
  expect(await text()).not.toContain('wartet')
  expect(await text()).not.toContain('nach-sitzung')
  await ui.press({ key: 'klappe' })
  expect(await text()).toContain('nach-sitzung')
  expect(await text()).toContain('nach-fenster')
  expect(await text()).toContain('wartet auf einen Platz')
  expect(await text()).not.toContain('kaputt')
  expect(await text()).not.toContain('erledigt')
  expect(await text()).not.toContain('fremd')
  expect(await text()).not.toContain('ohne')
  expect(said).toHaveLength(1)
  expect(said[0]).toContain('claude-agent-deck\\bin\\deck-worker.exe" resume kaputt')
  expect(said[0]).not.toContain('fremd')
  await ui.unmount()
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
