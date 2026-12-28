package com.bloodkite.browser.page

import org.json.JSONObject

/** Sound or video that a page plays, or has paused. */
data class Media(
    val playing: Boolean,
    val title: String,
    val artist: String,
    /** Address of its picture, or empty. */
    val art: String,
    /** Seconds. The duration is negative while it isn't known, and for live streams. */
    val position: Double,
    val duration: Double,
    val rate: Double,
    val hasNext: Boolean,
    val hasPrevious: Boolean,
) {
    companion object {
        /** Name of the object that [SCRIPT] talks to the app with. */
        const val CHANNEL = "bloodkiteMedia"

        fun of(said: JSONObject): Media {
            val can = said.optJSONArray("can")?.let { a -> List(a.length()) { a.optString(it) } }.orEmpty()
            fun number(name: String, other: Double) = said.optDouble(name, other).takeIf { it.isFinite() } ?: other
            return Media(
                said.optBoolean("playing"), said.optString("title").take(200), said.optString("artist").take(200),
                said.optString("art").takeIf { it.length < 2000 && Regex("https?://.*", RegexOption.DOT_MATCHES_ALL).matches(it) }.orEmpty(),
                number("position", 0.0), number("duration", -1.0), number("rate", 1.0), "nexttrack" in can, "previoustrack" in can,
            )
        }

        /**
         * Runs in every frame before its own scripts, and tells the app what plays there. Android's web view has no
         * `navigator.mediaSession`, where sites put the title, the picture and what their next button does, so this
         * adds one. Muted video and sounds shorter than five seconds aren't worth a notification.
         */
        const val SCRIPT = """(()=>{const out=window.$CHANNEL;if(!out)return;
            let now=null,told='',checked=0;const does={},watched=new WeakSet(),d=document;
            const say=o=>out.postMessage(JSON.stringify(o));
            const loud=v=>!v.muted&&v.volume>0&&!(isFinite(v.duration)&&v.duration<5);
            const tell=always=>{if(!now)return;const m=ms.metadata||{},a=[...(m.artwork||[])].pop();let art=a&&a.src||now.poster||'';
                try{art=art&&new URL(art,location.href).href}catch(e){art=''}
                const o={playing:!now.paused&&!now.ended,title:String(m.title||d.title||''),artist:String(m.artist||''),art,
                    duration:isFinite(now.duration)?now.duration:-1,rate:now.playbackRate,can:Object.keys(does).filter(k=>does[k])};
                const text=JSON.stringify(o);if(!always&&text===told)return;told=text;o.position=now.currentTime;say(o)};
            const end=()=>{if(now){now=null;told='';say({none:true})}};
            let native=navigator.mediaSession,ms=native;
            if(!native){let meta=null,state='none';ms={get metadata(){return meta},set metadata(m){meta=m;tell()},
                    get playbackState(){return state},set playbackState(s){state=s},setPositionState(){},setActionHandler(){}};
                Object.defineProperty(navigator,'mediaSession',{value:ms,configurable:true})}
            if(!window.MediaMetadata)window.MediaMetadata=class MediaMetadata{constructor(o={}){this.title=o.title||'';this.artist=o.artist||'';this.album=o.album||'';this.artwork=o.artwork||[]}};
            const set=ms.setActionHandler;ms.setActionHandler=(what,f)=>{does[what]=f;if(native)set.call(native,what,f);tell()};
            const size=()=>{const f=d.fullscreenElement,v=f&&(f.matches('video')?f:f.querySelector('video'));
                if(v&&v.videoWidth)say({full:v.videoWidth>v.videoHeight?'wide':'tall'})};
            const heard=e=>{const v=e.target;if(!(v instanceof HTMLMediaElement))return;const t=e.type;
                if(t==='resize'||t==='loadedmetadata')size();
                if((t==='playing'||t==='volumechange'&&!v.paused)&&loud(v))now=v;
                if(v!==now)return;
                if(t==='volumechange'&&!loud(v))return end();
                if(t==='timeupdate'){if(Date.now()-checked>2000){checked=Date.now();tell()}return}
                if(t==='emptied')return setTimeout(()=>{if(v===now&&!v.readyState)end()},3000);
                tell(t!=='volumechange')};
            const events=['playing','pause','ended','seeked','ratechange','durationchange','volumechange','timeupdate','emptied','loadedmetadata','resize'];
            for(const t of events)d.addEventListener(t,heard,true);
            const play=HTMLMediaElement.prototype.play;
            HTMLMediaElement.prototype.play=function play_(){
                if(!this.isConnected&&!watched.has(this)){watched.add(this);for(const t of events)this.addEventListener(t,heard)}
                return play.apply(this,arguments)};
            d.addEventListener('fullscreenchange',size,true);
            addEventListener('pagehide',end);
            const names={play:'play',pause:'pause',next:'nexttrack',previous:'previoustrack',back:'seekbackward',forward:'seekforward',seek:'seekto'};
            out.onmessage=e=>{const [what,at]=String(e.data).split(':'),f=does[names[what]];
                if(f)try{return f({action:names[what],seekTime:+at,seekOffset:10,fastSeek:false})}catch(x){}
                const v=now;if(!v)return;
                if(what==='play')v.play().catch(()=>{});else if(what==='pause')v.pause();
                else if(what==='seek')v.currentTime=+at;else if(what==='back')v.currentTime-=10;else if(what==='forward')v.currentTime+=10}})()"""
    }
}
