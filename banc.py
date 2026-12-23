"""Banc temporaire : démarrages répétés et repos du vrai Alfred, sur un espace inventé de 40 modules."""
import json, os, pathlib, statistics, subprocess, sys, time, urllib.request
import psutil

EXE = pathlib.Path(sys.argv[1]).resolve()
RUNS, MINUTES = int(sys.argv[2]), int(sys.argv[3])
DATA = pathlib.Path(os.environ["APPDATA"]) / "app.alfred.desktop"
SPACE = pathlib.Path(os.environ["RUNNER_TEMP"]) / "espace-banc"
VERIFY = DATA / "verify.json"


def fill(count=40):
    for i in range(count):
        d = SPACE / "modules" / f"banc{i}"
        (d / "migrations").mkdir(parents=True, exist_ok=True)
        functions = [{"id": f"fonction-{n}", "description": "Lit les éléments du service et les range dans la base du module. " * 5} for n in range(12)]
        manifest = {"id": f"banc{i}", "name": f"Banc {i}", "version": "1.0.0", "description": "Module du banc.", "functions": functions,
                    "states": [{"id": "liste", "description": "Liste", "schema": {"type": "array"}}]}
        (d / "module.json").write_text(json.dumps(manifest, indent=2, ensure_ascii=False), encoding="utf-8")
        for n, sql in enumerate([f"CREATE TABLE banc{i}_notes (id INTEGER PRIMARY KEY, titre TEXT, fait INTEGER);",
                                 f"CREATE INDEX banc{i}_notes_fait ON banc{i}_notes (fait);",
                                 f"ALTER TABLE banc{i}_notes ADD COLUMN corps TEXT;"]):
            (d / "migrations" / f"000{n}.sql").write_text(sql, encoding="utf-8")


def call(route, body=None, wait=60):
    info = json.loads(VERIFY.read_text(encoding="utf-8"))
    request = urllib.request.Request(f"http://127.0.0.1:{info['port']}/__verify/{route}", json.dumps(body or {}).encode(),
                                     {"authorization": f"Bearer {info['token']}", "content-type": "application/json"})
    with urllib.request.urlopen(request, timeout=wait) as answer:
        return json.loads(answer.read())


def js(script):
    answer = call("eval", {"script": script, "timeoutMs": 30000})
    if not answer.get("ok"):
        raise RuntimeError(str(answer)[:500])
    return answer["value"]


def invoke(command, args=None):
    return js(f"return await window.__TAURI_INTERNALS__.invoke('alfred_invoke', {{ command: {json.dumps(command)}, args: {json.dumps(args or {})} }});")


def until(work, limit=90):
    end = time.time() + limit
    last = None
    while time.time() < end:
        try:
            value = work()
            if value:
                return value
        except Exception as error:
            last = error
        time.sleep(0.05)
    raise TimeoutError(f"{last}")


def start():
    VERIFY.unlink(missing_ok=True)
    before = time.time() * 1e6
    process = subprocess.Popen([str(EXE)], cwd=EXE.parent)
    try:
        until(VERIFY.is_file)
        until(lambda: js("return 1"))
    except Exception:
        print("PANNE : code", process.poll())
        raise
    return process, before


def stop(process):
    try:
        call("quit")
    except Exception:
        pass
    try:
        process.wait(20)
    except subprocess.TimeoutExpired:
        print("fermeture forcée")
        process.kill()
        process.wait()
    time.sleep(1.5)


def show(name, values):
    values = sorted(values)
    p95 = values[round((len(values) - 1) * 0.95)]
    print(f"BANC | {name} | n={len(values)} | médiane {statistics.median(values):.1f} ms | p95 {p95:.1f} | max {values[-1]:.1f}", flush=True)


def ready():
    marks = [name for name, _ in call("banc")["marks"]]
    return "espace : description rendue" in marks and js("return performance.getEntriesByName('menu').length") > 0


def measure(before):
    until(ready)
    front = js("""const paint = performance.getEntriesByName('first-contentful-paint')[0];
      const at = (name) => performance.getEntriesByName(name)[0]?.startTime;
      return { origin: performance.timeOrigin, paint: paint?.startTime, script: at('script'), menu: at('menu') };""")
    marks = call("banc")["marks"]
    result, previous, steps = {}, before, {}
    for name, at in marks:
        if name.startswith("espace :"):
            continue
        steps[name] = (at - previous) / 1000
        result[name] = (at - before) / 1000
        previous = at
    space = [(name, at) for name, at in marks if name.startswith("espace :")]
    for (_, begun), (name, at) in zip(space, space[1:]):
        steps[name] = (at - begun) / 1000
    result["espace demandé"] = (space[0][1] - before) / 1000
    result["espace rouvert"] = (space[-1][1] - before) / 1000
    origin = front["origin"] * 1000
    for key, name in [("script", "interface : script lancé"), ("paint", "interface : premier dessin"), ("menu", "interface : menu affiché")]:
        if front[key] is not None:
            result[name] = (origin - before) / 1000 + front[key]
    result["interface : page demandée"] = (origin - before) / 1000
    return result, steps


def idle(label, process):
    parent = psutil.Process(process.pid)
    names = {}
    for minute in range(MINUTES):
        def seen():
            cpu, io, counts = parent.cpu_times(), parent.io_counters(), call("banc")["counts"]
            web = 0.0
            for child in parent.children(recursive=True):
                try:
                    times = child.cpu_times(); web += times.user + times.system; names[child.name()] = 1
                except psutil.Error:
                    pass
            return time.time(), cpu.user + cpu.system, io, counts, web
        a = seen(); time.sleep(60); b = seen()
        long = b[0] - a[0]
        print(f"REPOS | {label} | minute {minute + 1} ({long:.1f} s) | processeur Alfred {(b[1]-a[1])*1000:.0f} ms, processus enfants {(b[4]-a[4])*1000:.0f} ms"
              f" | lectures {b[2].read_count-a[2].read_count}, {(b[2].read_bytes-a[2].read_bytes)/1e6:.2f} Mo | écritures {b[2].write_count-a[2].write_count}, {(b[2].write_bytes-a[2].write_bytes)/1e6:.2f} Mo"
              f" | autres accès {b[2].other_count-a[2].other_count} | mémoire {parent.memory_info().private/1e6:.0f} Mo", flush=True)
        for name, (count, spent) in b[3].items():
            old = a[3].get(name, [0, 0])
            print(f"REPOS | {label} | {name} : {count-old[0]} fois, {(spent-old[1])/1e6:.0f} ms", flush=True)
    print("processus enfants :", ", ".join(names))


print("machine :", psutil.cpu_count(), "fils,", round(psutil.virtual_memory().total / 1e9), "Go")
process, before = start()
print("premier lancement, sans espace :", json.dumps({name: round((at - before) / 1000) for name, at in call("banc")["marks"]}, ensure_ascii=False))
time.sleep(45)
idle("aucun espace", process)
fill()
try:
    invoke("space.open", {"path": str(SPACE), "name": "Banc"})
finally:
    print("écran :", js("return document.body.innerText.slice(0, 600)").replace("\n", " / "))
time.sleep(3)
stop(process)

all_results, all_steps, order = {}, {}, []
for run in range(RUNS + 1):
    process, before = start()
    try:
        result, steps = measure(before)
    except Exception as error:
        print("PANNE au lancement", run, error, json.dumps(call("banc")["marks"], ensure_ascii=False)[:1500])
        print("écran :", js("return document.body.innerText.slice(0, 600)"))
        raise
    if run == 0:
        print("premier lancement avec l’espace (écarté) :", json.dumps({k: round(v) for k, v in result.items()}, ensure_ascii=False))
    else:
        for name, value in result.items():
            all_results.setdefault(name, []).append(value)
        for name, value in steps.items():
            all_steps.setdefault(name, []).append(value)
    if run < RUNS:
        stop(process)
for name, values in all_results.items():
    show("démarrage, depuis le lancement : " + name, values)
for name, values in all_steps.items():
    show("démarrage, durée de l’étape : " + name, values)
time.sleep(60)
idle("40 modules", process)
stop(process)
