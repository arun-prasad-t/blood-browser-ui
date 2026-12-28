// For a day only: plays the same pages in our app and in Chromium's bare WebView shell, with the same web view.
import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
const out = process.argv[2]; mkdirSync(out, { recursive: true });
const adb = (...a) => { try { return execFileSync('adb', a, { timeout: 30000, maxBuffer: 1 << 27, stdio: ['ignore', 'pipe', 'pipe'] }); } catch (e) { return Buffer.from(String(e.stderr ?? e)); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const APPS = { ours: ['com.bloodui.browser', 'com.bloodkite.browser.MainActivity'], shell: ['org.chromium.webview_shell', 'org.chromium.webview_shell.WebViewBrowserActivity'] };
const SITES = { w3schools: 'https://www.w3schools.com/html/html5_video.asp', hlsjs: 'https://hlsjs.video-dev.org/demo/', ted: 'https://www.ted.com/talks/sir_ken_robinson_do_schools_kill_creativity', tiktok: 'https://www.tiktok.com/' };
const LOOK = `JSON.stringify([...document.querySelectorAll('video')].map(v=>({t:+v.currentTime.toFixed(2),paused:v.paused,ready:v.readyState,net:v.networkState,err:v.error&&v.error.message,size:v.videoWidth+'x'+v.videoHeight,w:Math.round(v.getBoundingClientRect().width),frames:v.getVideoPlaybackQuality().totalVideoFrames,dropped:v.getVideoPlaybackQuality().droppedVideoFrames,buf:[...Array(v.buffered.length).keys()].map(i=>[v.buffered.start(i).toFixed(2),v.buffered.end(i).toFixed(2)].join('-')).join()})))`;
const PLAY = `(async()=>{const v=[...document.querySelectorAll('video')].sort((a,b)=>b.videoWidth-a.videoWidth)[0];if(!v)return 'no video';v.muted=true;return Promise.race([v.play().then(()=>'playing',e=>e.name+': '+e.message),new Promise(r=>setTimeout(()=>r('pending'),4000))])})()`;
const ask = async (t, expression) => { const ws = new WebSocket(t.webSocketDebuggerUrl.replace(/ws:\/\/[^/]*/, 'ws://localhost:9333'));
  try { await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; setTimeout(no, 5000); });
    return await new Promise((r) => { ws.onmessage = ({ data }) => r(JSON.parse(data).result?.result?.value); setTimeout(() => r('no answer'), 8000); ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression, awaitPromise: true, returnByValue: true, userGesture: true } })); });
  } catch { return 'closed'; } finally { ws.close(); } };
console.log(adb('shell', 'dumpsys media.player | grep -iE "avc|aac|vp9|opus" | head -30').toString());
console.log(adb('shell', 'dumpsys audio | grep -iE "output|speaker" | head -8; ls /dev/snd; dumpsys media.audio_flinger | head -40').toString());
for (const [site, url] of Object.entries(SITES)) for (const [who, [app, activity]] of Object.entries(APPS)) {
  adb('shell', 'pm', 'clear', app); adb('logcat', '-c');
  adb('shell', `am start -n ${app}/${activity} -a android.intent.action.VIEW -d '${url}'`);
  console.log(`\n##### ${site} ${who}`);
  let page = null;
  for (let i = 0; i < 25 && !page; i++) { await sleep(1000); const pid = adb('shell', 'pidof', app).toString().trim().split(/\s+/)[0];
    adb('forward', 'tcp:9333', `localabstract:webview_devtools_remote_${pid}`);
    try { page = (await (await fetch('http://localhost:9333/json', { signal: AbortSignal.timeout(4000) })).json()).find((t) => t.url.includes(new URL(url).hostname.replace('www.', ''))); } catch { /* not yet */ } }
  if (!page) { console.log('no page'); continue; }
  await sleep(8000); console.log('before', await ask(page, LOOK)); console.log('play', await ask(page, PLAY));
  for (let i = 0; i < 3; i++) { await sleep(3000); console.log('then', await ask(page, LOOK)); }
  writeFileSync(`${out}/${site}-${who}.png`, adb('exec-out', 'screencap', '-p')); writeFileSync(`${out}/${site}-${who}.log`, adb('logcat', '-d'));
  adb('shell', 'am', 'force-stop', app);
}
