"""Drives the engine the way the app does: through a pipe, one page, one tile, one tap and some typing."""
import base64, json, os, subprocess, sys, time

shell = 'exec "$0" "$@" 3<&0 4>&1 >/dev/null </dev/null'
p = subprocess.Popen(["/system/bin/sh" if os.path.exists("/system/bin/sh") else "sh", "-c", shell, sys.argv[1],
                      "--remote-debugging-pipe", "--no-startup-window", "--process-per-page"],
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE)
buffer, last = b"", 0


def ask(method, session=None, **params):
    global buffer, last
    last += 1
    message = {"id": last, "method": method, "params": params}
    if session:
        message["sessionId"] = session
    p.stdin.write(json.dumps(message).encode() + b"\0")
    p.stdin.flush()
    while True:
        while b"\0" not in buffer:
            data = os.read(p.stdout.fileno(), 1 << 20)
            assert data, "the engine stopped"
            buffer += data
        one, _, buffer = buffer.partition(b"\0")
        answer = json.loads(one)
        if answer.get("id") == last:
            assert "result" in answer, answer
            return answer["result"]


def value(script):
    return ask("Runtime.evaluate", page, expression=script, returnByValue=True)["result"].get("value")


print(ask("Browser.getVersion")["revision"])
target = ask("Target.createTarget", url="about:blank")["targetId"]
page = ask("Target.attachToTarget", targetId=target, flatten=True)["sessionId"]
ask("Emulation.setDeviceMetricsOverride", page, width=390, height=700, deviceScaleFactor=2.625, mobile=True)
html = "<body style='margin:0'><button style='width:200px;height:50px' onclick='this.textContent=1'>go</button><input id=i>" + "<p>text</p>" * 500
ask("Page.navigate", page, url="data:text/html," + html)
time.sleep(1)
start = time.time()
tile = ask("Page.captureScreenshot", page, format="webp", captureBeyondViewport=True,
           clip={"x": 0, "y": 512, "width": 390, "height": 512, "scale": 1})["data"]
print("tile: %d bytes in %.0f ms" % (len(base64.b64decode(tile)), (time.time() - start) * 1000))
for kind in ("mousePressed", "mouseReleased"):
    ask("Input.dispatchMouseEvent", page, type=kind, x=50, y=20, button="left", clickCount=1)
assert value("document.querySelector('button').textContent") == "1", "the tap did nothing"
value("document.querySelector('#i').focus()")
ask("Input.insertText", page, text="abc")
assert value("document.querySelector('#i').value") == "abc", "typing did nothing"
p.stdin.close()
p.wait(5)
print("ok")
