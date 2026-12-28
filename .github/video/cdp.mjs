import { spawn } from 'node:child_process';
export async function blood(bin, args = []) {
  const p = spawn(bin, ['--remote-debugging-pipe', '--no-startup-window', '--process-per-page', ...args], { stdio: ['ignore', 'ignore', 'ignore', 'pipe', 'pipe'] });
  let id = 0, buf = Buffer.alloc(0); const waits = new Map(), hears = [];
  p.stdio[4].on('data', (d) => { buf = Buffer.concat([buf, d]); let i; while ((i = buf.indexOf(0)) >= 0) { const m = JSON.parse(buf.subarray(0, i)); buf = buf.subarray(i + 1); if (m.id) { waits.get(m.id)?.(m); waits.delete(m.id); } else hears.forEach((h) => h(m)); } });
  const send = (method, params = {}, sessionId) => new Promise((r) => { const n = ++id; waits.set(n, r); p.stdio[3].write(JSON.stringify({ id: n, method, params, sessionId }) + '\0'); setTimeout(() => r({ error: 'slow' }), 15000); });
  return { send, on: (h) => hears.push(h), end: () => p.kill() };
}
