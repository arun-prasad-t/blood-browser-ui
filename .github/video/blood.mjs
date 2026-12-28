// For a day only: what video sites ask of Blood itself, before and after someone presses play.
import { mkdirSync, writeFileSync } from 'node:fs';
import { blood } from './cdp.mjs';
const [bin, out] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const HOOK = `(()=>{if(window.__log)return;const log=window.__log=[];const note=(what,e)=>{if(log.length<40)log.push(what+(e&&e.tagName?' '+e.tagName+(e.isConnected?' in page':' loose')+(e.muted?' muted':'')+(e.loop?' loop':'')+(e.autoplay?' autoplay':'')+' '+String(e.currentSrc||e.src||'').slice(0,40):''))};
const P=HTMLMediaElement.prototype;for(const n of ['play','load','canPlayType']){const f=P[n];P[n]=function(...a){note(n+'('+(a[0]||'')+')',this);return f.apply(this,a)}}
const d=Object.getOwnPropertyDescriptor(P,'src');if(d&&d.set)Object.defineProperty(P,'src',{...d,set(v){note('src='+String(v).slice(0,40),this);d.set.call(this,v)}});
const c=Document.prototype.createElement;Document.prototype.createElement=function(t,...r){const e=c.call(this,t,...r);if(/^(video|audio)$/i.test(t))note('create '+t);return e};
const A=window.Audio;if(A)window.Audio=function(s){note('new Audio '+(s||''));return s===undefined?new A():new A(s)};
const s=Element.prototype.attachShadow;Element.prototype.attachShadow=function(o){if(o.mode==='closed')note('closed shadow on '+this.tagName);return s.call(this,o)}})()`;
const STATE = `(()=>{const deep=(d)=>{let v=[...d.querySelectorAll('video,audio')];for(const e of d.querySelectorAll('*'))if(e.shadowRoot)v=v.concat(deep(e.shadowRoot).map(x=>(x.__shadow=1,x)));return v};
return{url:location.href.slice(0,110),title:document.title.slice(0,50),log:window.__log,frames:[...document.querySelectorAll('iframe')].map(f=>f.src.slice(0,70)+' '+Math.round(f.getBoundingClientRect().width)).filter(s=>!/^ /.test(s)).slice(0,8),
media:deep(document).slice(0,5).map(v=>{const r=v.getBoundingClientRect();return[v.tagName,v.__shadow?'shadow':'',Math.round(r.width)+'x'+Math.round(r.height),v.muted?'muted':'',v.loop?'loop':'',v.autoplay?'autoplay':'',v.controls?'controls':'',(v.src||'').slice(0,40)].join(' ')})}})()`;
const PLAY = `(()=>{const seen=(e)=>{const r=e.getBoundingClientRect();return r.width>8&&r.height>8&&r.top>=0&&r.top<innerHeight-20&&r.left>=0};
const deep=(d)=>{let v=[...d.querySelectorAll('button,a,[role=button],[class*=play i],[aria-label*=play i],[data-testid*=play i]')];for(const e of d.querySelectorAll('*'))if(e.shadowRoot)v=v.concat(deep(e.shadowRoot));return v};
const name=(e)=>[e.getAttribute('aria-label'),e.className?.baseVal??e.className,e.title,e.dataset?.testid].join(' ');
const e=deep(document).filter(seen).find(e=>/play/i.test(name(e))&&!/playlist|autoplay|display/i.test(name(e)));if(!e)return null;const r=e.getBoundingClientRect();return{x:r.x+r.width/2,y:r.y+r.height/2,what:e.tagName+' '+name(e).slice(0,80)}})()`;
const SITES = {
  archive: 'https://archive.org/details/BigBuckBunny_124', dailymotion: 'https://www.dailymotion.com/video/x8m8t0o', twitch: 'https://www.twitch.tv/monstercat', vimeo: 'https://vimeo.com/76979871',
  facebook: 'https://www.facebook.com/watch/', bbc: 'https://www.bbc.com/news/videos', shaka: 'https://shaka-project.github.io/shaka-player/demo/', spotify: 'https://open.spotify.com/', soundcloud: 'https://soundcloud.com/discover',
  instagram: 'https://www.instagram.com/reels/', reddit: 'https://www.reddit.com/r/videos/', cnn: 'https://www.cnn.com/videos', ndtv: 'https://www.ndtv.com/video', jiosaavn: 'https://www.jiosaavn.com/', bilibili: 'https://www.bilibili.com/', plyr: 'https://plyr.io/', videojs: 'https://videojs.com/', jw: 'https://developer-tools.jwplayer.com/stream-tester', 'youtube-results': 'https://m.youtube.com/results?search_query=big+buck+bunny', rumble: 'https://rumble.com/', imdb: 'https://www.imdb.com/video/vi1015463705/', apple: 'https://trailers.apple.com/',
};
const PHONE = 'Mozilla/5.0 (Linux; Android 15; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/151.0.0.0 Mobile Safari/537.36';
const b = await blood(bin);
const visit = async ([name, url]) => {
  const { result } = await b.send('Target.createTarget', { url: 'about:blank' });
  const s = (await b.send('Target.attachToTarget', { targetId: result.targetId, flatten: true })).result.sessionId;
  const errors = []; b.on((m) => { if (m.sessionId === s && m.method === 'Runtime.exceptionThrown') errors.push((m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text).slice(0, 160)); });
  for (const m of ['Page.enable', 'Runtime.enable']) await b.send(m, {}, s);
  await b.send('Emulation.setDeviceMetricsOverride', { width: 412, height: 800, deviceScaleFactor: 1, mobile: true }, s);
  await b.send('Emulation.setUserAgentOverride', { userAgent: PHONE }, s);
  await b.send('Page.addScriptToEvaluateOnNewDocument', { source: HOOK }, s);
  await b.send('Page.navigate', { url }, s);
  const ask = async (e) => { const r = await b.send('Runtime.evaluate', { expression: e, returnByValue: true }, s); return r.result?.result?.value ?? r.result?.exceptionDetails?.exception?.description ?? r.error; };
  const shot = async (n) => { const r = await b.send('Page.captureScreenshot', { format: 'png' }, s); if (r.result?.data) writeFileSync(`${out}/${name}-${n}.png`, Buffer.from(r.result.data, 'base64')); };
  await sleep(14000);
  const lines = [`\n##### ${name}`, 'loaded ' + JSON.stringify(await ask(STATE))];
  await shot(1);
  const at = await ask(PLAY);
  lines.push('play button ' + JSON.stringify(at));
  if (at?.x) {
    await ask('window.__log&&(__log.length=0)');
    for (const type of ['mousePressed', 'mouseReleased']) await b.send('Input.dispatchMouseEvent', { type, x: at.x, y: at.y, button: 'left', clickCount: 1 }, s);
    await sleep(7000);
    lines.push('pressed ' + JSON.stringify(await ask(STATE)));
    await shot(2);
  }
  if (errors.length) lines.push('errors ' + JSON.stringify([...new Set(errors)].slice(0, 5)));
  console.log(lines.join('\n'));
  await b.send('Target.closeTarget', { targetId: result.targetId });
};
const all = Object.entries(SITES);
await Promise.all([0, 1, 2].map(async () => { while (all.length) await visit(all.shift()).catch((e) => console.log('failed', e)); }));
b.end(); process.exit();
