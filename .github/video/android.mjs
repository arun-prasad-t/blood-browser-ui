// For a day only: opens real video sites in the test app over adb and writes down what their videos do.
import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
const [out, ...only] = process.argv.slice(2);
const app = 'com.bloodui.browser';
mkdirSync(out, { recursive: true });
const adb = (...a) => { try { return execFileSync('adb', a, { timeout: 30000, maxBuffer: 1 << 26, stdio: ['ignore', 'pipe', 'ignore'] }); } catch (e) { return Buffer.from(''); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const shot = (name) => writeFileSync(`${out}/${name}.png`, adb('exec-out', 'screencap', '-p'));
const STATE = `(()=>{const all=(d)=>{let v=[...d.querySelectorAll('video,audio')];for(const e of d.querySelectorAll('*'))if(e.shadowRoot)v=v.concat(all(e.shadowRoot));return v};
 return JSON.stringify({url:location.href.slice(0,120),title:document.title.slice(0,60),hidden:document.hidden,mse:!!window.MediaSource,eme:!!navigator.requestMediaKeySystemAccess,frames:[...document.querySelectorAll('iframe')].map(f=>f.src.slice(0,60)).filter(s=>/play|video|embed/.test(s)),
 videos:all(document).slice(0,4).map(v=>{const r=v.getBoundingClientRect();return{t:+v.currentTime.toFixed(1),paused:v.paused,ready:v.readyState,net:v.networkState,err:v.error&&v.error.code+' '+v.error.message,muted:v.muted,size:v.videoWidth+'x'+v.videoHeight,box:[r.x,r.y,r.width,r.height].map(Math.round),src:(v.currentSrc||'').slice(0,50)}}),dpr:devicePixelRatio,text:document.body?.innerText.replace(/\\s+/g,' ').slice(0,200)})})()`;
const asking = async (target, expression, listen = 0) => {
  const ws = new WebSocket(target.webSocketDebuggerUrl.replace(/ws:\/\/[^/]*/, 'ws://localhost:9333'));
  const logs = [];
  try {
    await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; setTimeout(no, 5000); });
    let id = 0; const waits = {};
    ws.onmessage = ({ data }) => {
      const m = JSON.parse(data);
      if (m.id) waits[m.id]?.(m.result);
      if (m.method === 'Runtime.consoleAPICalled' && m.params.type === 'error') logs.push(m.params.args.map((a) => a.value ?? a.description).join(' ').slice(0, 200));
      if (m.method === 'Log.entryAdded' && m.params.entry.level === 'error') logs.push((m.params.entry.text + ' ' + (m.params.entry.url ?? '')).slice(0, 220));
    };
    const send = (method, params = {}) => new Promise((r) => { const n = ++id; waits[n] = r; ws.send(JSON.stringify({ id: n, method, params })); setTimeout(() => r(null), 5000); });
    if (listen) { await send('Runtime.enable'); await send('Log.enable'); await sleep(listen); }
    const r = await send('Runtime.evaluate', { expression, returnByValue: true });
    return { value: r?.result?.value, logs: [...new Set(logs)].slice(0, 12) };
  } catch (e) { return { value: null, logs }; } finally { ws.close(); }
};
const pages = async () => {
  const pid = adb('shell', 'pidof', app).toString().trim().split(/\s+/)[0];
  if (!pid) return null;
  adb('forward', 'tcp:9333', `localabstract:webview_devtools_remote_${pid}`);
  try { return (await (await fetch('http://localhost:9333/json', { signal: AbortSignal.timeout(5000) })).json()).filter((t) => /^http/.test(t.url)); } catch { return []; }
};
const SITES = {
  'youtube-watch': 'https://www.youtube.com/watch?v=aqz-KE-bpKQ', 'youtube-home': 'https://m.youtube.com/', 'youtube-short': 'https://m.youtube.com/shorts/',
  vimeo: 'https://vimeo.com/76979871', dailymotion: 'https://www.dailymotion.com/video/x8m8t0o', direct: 'https://www.w3schools.com/html/mov_bbb.mp4', plyr: 'https://plyr.io/', cnn: 'https://www.cnn.com/videos', wikipedia: 'https://en.wikipedia.org/wiki/Kite', github: 'https://github.com/about', twitch: 'https://www.twitch.tv/directory', archive: 'https://archive.org/details/BigBuckBunny_124',
  ted: 'https://www.ted.com/talks/sir_ken_robinson_do_schools_kill_creativity', w3schools: 'https://www.w3schools.com/html/html5_video.asp', shaka: 'https://shaka-player-demo.appspot.com/demo/#autoplay=true;uilang=en',
  drm: 'https://bitmovin.com/demos/drm', tiktok: 'https://www.tiktok.com/', instagram: 'https://www.instagram.com/', facebook: 'https://www.facebook.com/watch/', bbc: 'https://www.bbc.com/news/videos', hlsjs: 'https://hlsjs.video-dev.org/demo/', netflix: 'https://www.netflix.com/', hotstar: 'https://www.hotstar.com/', spotify: 'https://open.spotify.com/', x: 'https://x.com/',
};
for (const [name, url] of Object.entries(SITES)) {
  if (only.length && !only.includes(name)) continue;
  adb('shell', 'pm', 'clear', app);
  adb('shell', 'pm', 'grant', app, 'android.permission.POST_NOTIFICATIONS');
  adb('logcat', '-c');
  const at = Date.now();
  adb('shell', `am start -n ${app}/com.bloodkite.browser.MainActivity -a android.intent.action.VIEW -d '${url}'`);
  console.log(`\n##### ${name} ${url}`);
  let full = null;
  for (let i = 0; i < 25; i++) {
    await sleep(1000);
    if (i === 3) shot(`${name}-1`);
    const now = await pages();
    if (now?.length) { full = now[0]; break; }
  }
  console.log(full ? `in full mode after ${((Date.now() - at) / 1000).toFixed(1)} s: ${full.url.slice(0, 100)}` : 'stayed in fast mode for 25 s');
  if (!full) { shot(`${name}-2`); console.log(adb('logcat', '-d', '-s', 'Blood', 'Browser', 'AndroidRuntime').toString().split('\n').slice(-12).join('\n')); continue; }
  shot(`${name}-2`);
  const first = await asking(full, STATE, 10000);
  shot(`${name}-3`);
  console.log('after 10 s', first.value, '\nerrors', first.logs);
  let state; try { state = JSON.parse(first.value); } catch { continue; }
  const v = state.videos.find((x) => x.box[2] > 50 && x.box[3] > 50);
  if (v && v.paused) {
    const x = Math.round((v.box[0] + v.box[2] / 2) * state.dpr), y = Math.round((v.box[1] + v.box[3] / 2) * state.dpr) + 63;
    console.log('tapping the video at', x, y);
    adb('shell', 'input', 'tap', `${x}`, `${y}`);
    await sleep(6000);
    const p = (await pages())?.[0];
    if (p) console.log('after the tap', (await asking(p, STATE, 2000)).value);
    shot(`${name}-4`);
  } else if (v) {
    await sleep(3000);
    console.log('later', (await asking(full, STATE)).value);
  }
  console.log(adb('logcat', '-d', '-s', 'Blood', 'Browser', 'AndroidRuntime', 'cr_MediaCodecBridge', 'chromium').toString().split('\n').filter((l) => / [EF] /.test(l)).slice(-6).join('\n').slice(0, 900));
}
