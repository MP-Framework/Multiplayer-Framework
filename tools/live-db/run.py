"""A real server with real scripts: saves, is killed in the middle, comes back. Test only, never merged."""
import os, pathlib, re, shutil, subprocess, sys, threading, time

exe, here = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path(__file__).parent
home = pathlib.Path(sys.argv[2]).resolve(); shutil.rmtree(home, ignore_errors=True); home.mkdir(parents=True)
bad = []
def check(what, ok, got=""):
    print("PASS" if ok else "FAIL", what, "" if ok else f"-> {got}", flush=True)
    if not ok: bad.append(what)

class Server:
    def __init__(self, env=None):
        self.lines = []
        self.p = subprocess.Popen([str(exe)], cwd=home, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                  env={**os.environ, "SIXM_TEST": "1", **(env or {})})
        threading.Thread(target=self.read, daemon=True).start()
    def read(self):
        for l in self.p.stdout:
            self.lines.append(l.decode("utf8", "replace").rstrip())
    def say(self, text): self.p.stdin.write((text + "\n").encode()); self.p.stdin.flush()
    def wait(self, pattern, seconds=60, after=0):
        end = time.time() + seconds
        while time.time() < end:
            for l in self.lines[after:]:
                m = re.search(pattern, l)
                if m: return m
            if self.p.poll() is not None and time.time() > end - seconds + 3: break
            time.sleep(0.05)
        return None
    def do(self, command, pattern, seconds=30):
        at = len(self.lines); self.say(command)
        m = self.wait(pattern, seconds, at)
        for l in self.lines[at:at + 6]: print("   |", l[:200])
        return m
    def results(self, own=""):
        for l in self.lines:
            if re.search(r"\b(FAIL|PASS|TIME|FOUND|RESULT)\b", l): print("  ", l[:220])
        fails = [l for l in self.lines if re.search(r"\bFAIL\b", l)]
        check("no script check failed " + own, not fails, fails)

print(subprocess.run([str(exe), "init"], cwd=home, capture_output=True, text=True).stdout[-300:])
toml = (home / "server.toml").read_text("utf8")
(home / "server.toml").write_text(re.sub(r'(?m)^bind = .*$', 'bind = "127.0.0.1:0"', toml), "utf8")
for r in ("dbtest", "dbother"): shutil.copytree(here / "resources" / r, home / "resources" / r)

print("== first start, then killed while saving")
s = Server()
check("the script finishes its checks", s.wait(r"RESULT", 90), s.lines[-30:])
check("it goes on saving", s.wait(r"CONFIRMED (\d+)", 60), s.lines[-10:])
theirs = lambda: [l for l in s.lines if "dbother" in l]
for what in ("other table hidden", "attach refused", "vacuum into refused", "pragma refused", "extension refused", "two statements refused", "endless query stopped", "giant text refused"):
    check(what, s.wait("PASS " + what, 15), theirs())
time.sleep(4)
s.p.kill(); s.p.wait(); time.sleep(0.5)
last = max([int(m.group(1)) for l in s.lines if (m := re.search(r"CONFIRMED (\d+)", l))] or [0])
s.results("(first start)")

print(f"== start again: {last} saves were confirmed before the kill")
s = Server(env={"SIXM_RESTART": "exit"})
m = s.wait(r"FOUND stopping=(\S+) confirmed=(\d+)", 60)
check("every confirmed save is still there", m and int(m.group(2)) >= last, (last, m and m.group(0), s.lines[-20:]))
check("the script runs again", s.wait(r"RESULT all passed", 90), s.lines[-20:])
s.results("(second start)")

print("== the owner's commands, while the script saves")
check("list", s.do("db list", r"dbtest\.db \d+ bytes"))
at = len(s.lines); s.say("stop dbtest"); time.sleep(1); s.say("start dbtest")
m = s.wait(r"FOUND stopping=(\S+) confirmed=(\d+)", 30, at)
check("a save made while the script stops arrives", m and m.group(1) == "1", m and m.group(0))
check("it runs again", s.wait(r"RESULT all passed", 60, at))
m = s.do("db backup dbtest", r"db snapshot dbtest\.db/(manual-\d+\.db)")
check("backup while saving", m); saved = m.group(1) if m else "x"
check("restore refuses while it runs", s.do(f"db restore dbtest {saved}", r"stop dbtest", 10))
s.do("stop dbtest", r"stop", 10); time.sleep(1)
check("restore works once it is stopped", s.do(f"db restore dbtest {saved}", r"db dbtest\.db restored"), s.lines[-8:])
(home / "data" / "import").mkdir(parents=True, exist_ok=True)
shutil.copy(here / "players.sql", home / "data" / "import" / "players.sql")
check("a MySQL file loads", s.do("db import dbtest players.sql", r"db dbtest\.db imported \d+"), s.lines[-8:])
check("its table is there", s.do("db list", r'"players"'))
at = len(s.lines); s.say("start dbtest")
m = s.wait(r"FOUND stopping=(\S+) confirmed=(\d+)", 30, at)
check("the restored state is the one from the backup", m and m.group(1) == "1", m and m.group(0))
check("it runs after the restore", s.wait(r"RESULT all passed", 60, at), s.lines[-12:])

print("== an ordinary stop of the server")
s.say("restart now")
try: s.p.wait(40)
except subprocess.TimeoutExpired: check("the server stops", False, s.lines[-10:]); s.p.kill()
before = int(m.group(1)) if m and m.group(1).isdigit() else 0
s = Server()
m = s.wait(r"FOUND stopping=(\S+) confirmed=(\d+)", 60)
check("the save made while stopping arrived", m and m.group(1).isdigit() and int(m.group(1)) > before, (before, m and m.group(0)))
s.p.kill(); s.p.wait()
panics = [l for l in s.lines if "panicked" in l]; check("no panic", not panics, panics)
print("RESULT:", "everything passed" if not bad else f"{len(bad)} failed: {bad}")
sys.exit(bool(bad))
