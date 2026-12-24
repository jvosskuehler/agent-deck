import { atom, read, update } from 'claude-code'
import type { Register } from 'claude-code'

import type { Worker } from '../types'
import { GAP, GREY, isMine, news, parse, phrase, rows, summary } from './lines'

const workers = atom({ plugin: 'arbeiter-zeile', key: 'workers' } as const, [])
const helpers = atom({ plugin: 'arbeiter-zeile', key: 'helpers' } as const, [])
const now = atom({ plugin: 'arbeiter-zeile', key: 'now' } as const, 0)
const isOpen = atom({ plugin: 'arbeiter-zeile', key: 'isOpen' } as const, false)

const MAX_ROWS = 12

export const register: Register = on => {
  const seen = new Map<string, { at: number; worker: Worker | null }>()
  const doing = new Map<string, string>()
  let isStarted = false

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
    const home = `${await $.env.get('LOCALAPPDATA')}\\claude-agent-deck`
    const folder = `${home}\\workers`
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
        const raw = await $.fs.read(`${folder}\\${f.name}`).catch(() => '')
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
      const found = news(mine, told, at, `${home}\\bin\\deck-worker.exe`)
      if (!found.text) return
      await $.store.set(key, found.told)
      void $.prompt.submit({ text: found.text })
    }

    await refresh().catch(() => undefined)
    $.clock.every(3000, () => refresh().catch(() => undefined))
    return next(e)
  })

  on('ui.render', { component: 'PromptHint' }, async ($, e, next) => {
    const [all, subs, at] = [await read($, workers), await read($, helpers), await read($, now)]
    const parts = summary(all, subs, (e.viewport?.columns ?? 80) - 4)
    if (parts.length === 0) return next(e)
    const { Box, Button, Text } = $.ui.resolve(e)
    const open = await read($, isOpen)
    const list = open ? rows(all, subs, at) : []
    const shown = list.slice(0, MAX_ROWS)
    return (
      <Box flexDirection="column">
        {await next(e)}
        <Button key="klappe" plain onPress={() => update($, isOpen, o => !o)}>
          <Text color={GREY}>{open ? '▾ ' : '▸ '}</Text>
          {parts.map((p, i) => (
            <Text key={String(i)} color={p.color} bold={p.bold}>{`${i ? ' '.repeat(GAP) : ''}${p.text}`}</Text>
          ))}
        </Button>
        {shown.map(r => (
          <Box key={r.key} flexDirection="row">
            <Box width={4} flexShrink={0}><Text color={r.mark.color}>{`  ${r.mark.text}`}</Text></Box>
            <Box width="36%" flexShrink={0}>{r.agentId ? <Button key={r.key} plain onPress={() => $.ui.view({ agentId: r.agentId })}>{r.name}</Button> : <Text wrap="truncate-end">{r.name}</Text>}</Box>
            <Box flexGrow={1} flexShrink={1} paddingLeft={1}><Text color={r.doing.color} wrap="truncate-end">{r.doing.text}</Text></Box>
            <Box flexShrink={0} paddingLeft={1}><Text color={GREY}>{r.time}</Text></Box>
          </Box>
        ))}
        {list.length > shown.length ? <Text color={GREY}>{`    +${list.length - shown.length} weitere`}</Text> : null}
      </Box>
    )
  })

  on('ui.render', { component: 'AgentRow' }, ($, e, next) => next({ ...e, props: { ...e.props, isHidden: true } }))
}
