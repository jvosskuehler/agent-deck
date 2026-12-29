import { atom, read, update } from 'claude-code'
import type { Register } from 'claude-code'

import type { Worker } from '../types'
import { GREY, isMine, move, news, parse, phrase, rows, summary } from './lines'

const workers = atom({ plugin: 'arbeiter-zeile', key: 'workers' } as const, [])
const helpers = atom({ plugin: 'arbeiter-zeile', key: 'helpers' } as const, [])
const now = atom({ plugin: 'arbeiter-zeile', key: 'now' } as const, 0)
const isOpen = atom({ plugin: 'arbeiter-zeile', key: 'isOpen' } as const, false)
const picked = atom({ plugin: 'arbeiter-zeile', key: 'picked' } as const, '')

const MAX_ROWS = 12

export const register: Register = on => {
  const seen = new Map<string, { at: number; worker: Worker | null }>()
  const doing = new Map<string, string>()
  let isStarted = false
  let isEmpty = true

  on('tool.call', ($, e, next) => {
    if (e.agentId) {
      const path = 'file_path' in e ? e.file_path : 'notebook_path' in e ? e.notebook_path : ''
      doing.set(e.agentId, phrase(e.tool, typeof path === 'string' ? path : ''))
    }
    return next(e)
  })

  on('session.start', async ($, e, next) => {
    // Arbeiter und andere Läufe ohne Fenster laden die Mod mit, zeigen aber nichts.
    if (!e.isInteractive || isStarted) return next(e)
    isStarted = true
    // Auf einem Server nennt das Deck den Ordner, und `deck-worker` steht dort im PATH.
    const home = (await $.env.get('AGENT_DECK_WORKER_HOME')) || `${await $.env.get('LOCALAPPDATA')}\\claude-agent-deck`
    const isLinux = home.startsWith('/')
    const folder = isLinux ? `${home}/workers` : `${home}\\workers`
    const exe = isLinux ? 'deck-worker' : `${home}\\bin\\deck-worker.exe`
    const shell = (await $.env.get('AGENT_DECK_SHELL')) ?? ''

    const refresh = async () => {
      const at = Math.floor((await $.clock.now()) / 1000)
      const running = (await $.agent.list()).filter(a => a.status === 'running')
      await update($, helpers, () => running.map(a => ({ id: a.id, title: a.description, doing: doing.get(a.id) ?? '', startedAt: a.startTime / 1000 })))
      await update($, now, () => at)
      if (!(await $.fs.exists(folder))) return
      const session = await $.session.id()
      const files = (await $.fs.list(folder)).filter(f => f.name.endsWith('.json') && !f.name.endsWith('.spec.json'))
      for (const f of files) {
        if (seen.get(f.name)?.at === f.mtimeMs) continue
        const raw = await $.fs.read(`${folder}${isLinux ? '/' : '\\'}${f.name}`).catch(() => '')
        seen.set(f.name, { at: f.mtimeMs, worker: parse(raw) })
      }
      const mine = files.flatMap(f => {
        const w = seen.get(f.name)?.worker
        return w && isMine(w, session, shell) ? [w] : []
      })
      await update($, workers, () => mine)
      if (!mine.some(w => w.phase === 'failed')) return
      const key = `gemeldet-${session}`
      const told = ((await $.store.get(key)) ?? []) as string[]
      const found = news(mine, told, at, exe)
      if (!found.text) return
      await $.store.set(key, found.told)
      void $.prompt.submit({ text: found.text })
    }

    await refresh().catch(() => undefined)
    $.clock.every(3000, () => refresh().catch(() => undefined))
    return next(e)
  })

  // Bei leerer Eingabe: ↓ klappt auf und geht durch die Subagents, ↑ zurück und zu, Enter öffnet.
  on('ui.key', { component: 'Prompt', key: ['down', 'up', 'return'] }, async ($, e, next) => {
    if (!isEmpty || e.ctrl || e.shift || e.meta) return next(e)
    const subs = await read($, helpers)
    if (summary(await read($, workers), subs) === '') return next(e)
    const m = move(e.key, await read($, isOpen), await read($, picked), subs.map(h => h.id))
    if (!m) return next(e)
    if (m.view) await $.ui.view({ agentId: m.view })
    await update($, isOpen, () => m.isOpen)
    await update($, picked, () => m.picked)
    return {}
  })

  on('ui.render', { component: 'PromptHint' }, async ($, e, next) => {
    isEmpty = !e.props.isDraft && !e.props.isShellMode
    const [all, subs, at] = [await read($, workers), await read($, helpers), await read($, now)]
    const count = summary(all, subs)
    if (!count) return next(e)
    const open = await read($, isOpen)
    const line = await next({ ...e, props: { ...e.props, tail: `${count} ${open ? '↑' : '↓'}` } })
    if (!open) return line
    const { Box, Button, Text } = $.ui.resolve(e)
    const chosen = await read($, picked)
    const list = rows(all, subs, at)
    const shown = list.slice(0, MAX_ROWS)
    return (
      <Box flexDirection="column">
        {line}
        {shown.map(r => (
          <Box key={r.key} flexDirection="row">
            <Box width={4} flexShrink={0}><Text color={r.mark.color}>{`  ${r.mark.text}`}</Text></Box>
            <Box width="36%" flexShrink={0}>{r.agentId ? <Button key={r.key} plain onPress={() => $.ui.view({ agentId: r.agentId })}>{r.agentId === chosen ? <Text inverse>{r.name}</Text> : r.name}</Button> : <Text wrap="truncate-end">{r.name}</Text>}</Box>
            <Box flexGrow={1} flexShrink={1} paddingLeft={1}><Text color={r.doing.color} wrap="truncate-end">{r.doing.text}</Text></Box>
            <Box flexShrink={0} paddingLeft={1}><Text color={GREY}>{r.time}</Text></Box>
          </Box>
        ))}
        {list.length > shown.length ? <Text color={GREY}>{`    +${list.length - shown.length} weitere`}</Text> : null}
      </Box>
    )
  })

  // Esc hielte einen laufenden Subagent an, statt zurückzuführen.
  on('ui.render', { component: 'AbovePrompt' }, async ($, e, next) => {
    if (!e.props.view.agentId) return next(e)
    const { Box, Button } = $.ui.resolve(e)
    return (
      <Box flexDirection="column">
        {await next(e)}
        <Button key="hauptchat" plain action="app:cycleDiffBase" onPress={() => $.ui.view({})}>{'← Zurück zum Hauptchat (Strg+X B)'}</Button>
      </Box>
    )
  })

  on('ui.render', { component: 'AgentRow' }, ($, e, next) => next({ ...e, props: { ...e.props, isHidden: true } }))
}
