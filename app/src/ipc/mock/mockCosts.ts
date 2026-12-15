// Beispieldaten des Kostenfensters für den Browser-Mock (`pnpm dev`): Kosten je Ticket
// über vier Zeiträume. Die Zahlen sind erfunden, aber in der Größenordnung echter Wochen.

import type { CostRange } from "../../bindings/CostRange";
import type { CostView } from "../../bindings/CostView";

const COLORED = ["DEMO-4258", "DEMO-4259", "DEMO-4116", "DEMO-3289", "DEMO-3879", "DEMO-4256", "DEMO-4254", "DEMO-4260"];

interface Spec {
  key: string;
  step: number;
  n: number;
  total: number;
  prev: number;
  /** Je Ticket: Anteil und Mitte des Höckers (0 bis 1). */
  mix: [string, number, number][];
}

const SPECS: Spec[] = [
  { key: "h1", step: 60, n: 60, total: 1.8e6, prev: 1.1e6, mix: [["DEMO-4258", 0.9, 0.6], ["", 0.1, 0.5]] },
  { key: "d1", step: 900, n: 96, total: 42e6, prev: 197e6, mix: [["DEMO-4258", 0.38, 0.95], ["DEMO-4254", 0.32, 0.7], ["DEMO-4259", 0.17, 0.75], ["DEMO-4260", 0.1, 0.65], ["", 0.03, 0.5]] },
  {
    key: "w1",
    step: 3600,
    n: 168,
    total: 637e6,
    prev: 351e6,
    mix: [["DEMO-4258", 0.13, 0.9], ["DEMO-4116", 0.13, 0.4], ["DEMO-4259", 0.1, 0.55], ["DEMO-3289", 0.08, 0.2], ["DEMO-3879", 0.05, 0.3], ["DEMO-4256", 0.05, 0.6], ["DEMO-4254", 0.03, 0.95], ["DEMO-4081", 0.12, 0.45], ["DEMO-4220", 0.11, 0.5], ["DEMO-4173", 0.06, 0.35], ["DEMO-4096", 0.05, 0.25], ["", 0.08, 0.5]],
  },
  {
    key: "m1",
    step: 21600,
    n: 120,
    total: 988e6,
    prev: 0,
    mix: [["DEMO-4258", 0.13, 0.9], ["DEMO-4116", 0.08, 0.75], ["DEMO-4259", 0.06, 0.8], ["DEMO-3289", 0.05, 0.6], ["DEMO-3879", 0.03, 0.7], ["DEMO-4256", 0.03, 0.8], ["DEMO-4189", 0.1, 0.6], ["DEMO-4173", 0.1, 0.65], ["", 0.37, 0.55]],
  },
];

function range(spec: Spec, now: number): CostRange {
  const last = Math.floor((now + 3600) / spec.step) * spec.step - 3600;
  const starts = Array.from({ length: spec.n }, (_, i) => last - (spec.n - 1 - i) * spec.step);
  let seed = spec.key.charCodeAt(0) * 31 + spec.n;
  const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  const series = spec.mix.map(([ticket, share, mid]) => {
    const raw = starts.map((s, i) => {
      const hour = new Date(s * 1000).getHours();
      const day = hour >= 8 && hour < 23 ? 1 : 0.05;
      const x = i / (spec.n - 1);
      return day * Math.exp(-((x - mid) ** 2) / 0.02) * (0.6 + rnd());
    });
    const sum = raw.reduce((a, b) => a + b, 0) || 1;
    const values = raw.map((v) => Math.round((v / sum) * spec.total * share));
    const v = spec.total * share;
    return { ticket, values, mix: { input: 0, output: Math.round(v * 0.18), write: Math.round(v * 0.28), read: Math.round(v * 0.54) } };
  });
  series.sort((a, b) => b.mix.read - a.mix.read);
  const models =
    spec.key === "w1" || spec.key === "m1"
      ? [
          { model: "claude-opus-5-5", value: spec.total * 0.75 },
          { model: "claude-fable-5-2", value: spec.total * 0.24 },
          { model: "claude-sonnet-5-5", value: spec.total * 0.01 },
        ]
      : [{ model: "claude-opus-5-5", value: spec.total }];
  return { key: spec.key, starts, stepS: spec.step, series, prev: spec.prev, models };
}

export function mockCosts(now: number): CostView {
  return { ranges: SPECS.map((s) => range(s, now)), colored: COLORED, firstAt: now - 14 * 86400, stand: now };
}
