export type Worker = {
  name: string
  phase: string
  doing: string
  startedAt: number
  endedAt: number
  lastEventAt: number
  waitUntil: number
  session: string
  shell: string
  isLost: boolean
  error: string
}

export type Helper = { id: string; title: string; doing: string; startedAt: number }

declare module 'claude-code' {
  interface PluginState {
    'arbeiter-zeile': { workers: Worker[]; helpers: Helper[]; now: number; isOpen: boolean; picked: string }
  }
}
