"""Preferences > About in the real window: pictures in both languages at two scales, and what its buttons do."""
import os, subprocess, sys, time
sys.path.insert(0, os.path.join(os.getcwd(), "tools", "windows"))
from bae_window import U, Bae, Results, until
from press_keys import press
from change_scale import scale
from use_mouse import Mouse
import ctypes as C


def ps(text):
    return subprocess.run(["powershell", "-NoProfile", "-Command", "[Console]::OutputEncoding=[Text.Encoding]::UTF8; " + text], capture_output=True, encoding="utf-8", errors="replace").stdout


def main():
    U.SetProcessDpiAwarenessContext(C.c_void_p(-4)); sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    exe, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2]); results, before = Results(), scale()
    print("screen", U.GetSystemMetrics(0), U.GetSystemMetrics(1), "scale", before, flush=True)
    try:
        for per_cent in (100, 200):
            # (A small screen has no 200 %: the largest there is then.)
            for wanted in ((100,) if per_cent == 100 else (200, 175, 150)):
                try:
                    scale(wanted); print("scale", wanted, flush=True); break
                except AssertionError as no:
                    print(no, flush=True)
            time.sleep(3)
            for lang, help_, about, report, number in (("zh-CN", "帮助", "关于 BAE", "报告问题...", "复制群号"), ("en", "Help", "About BAE", "Report a Problem...", "Copy Number")):
                bae = Bae(exe, os.path.join(out, f"{lang}-{per_cent}"), {"appearance.language": lang})
                until(bae.endpoint, 90, "endpoint"); bae.prepared(); bae.front(); mouse = Mouse(bae, "")
                # (The Chinese menus end with their letters.)
                if per_cent == 100 and lang == "en":
                    mouse.menu(help_, about)
                else:
                    # (The menu bar is elsewhere at this scale: by the page's name in Preferences.)
                    press("Ctrl+Alt+;"); page = "关于" if lang == "zh-CN" else "About"
                    at = until(lambda: [n for n in mouse.panels.once() if n[0] == page], 40, "page in Preferences"); _, l, t, r, b = at[-1]
                    mouse.hand.click(((l + r) / 2, (t + b) / 2))
                there = until(lambda: [n for n in mouse.panels.once() if n[0] == number], 40, None)
                results.add(bool(there), f"{lang} {per_cent} %: the page is there"); mouse.hand.go((5, 500)); time.sleep(2); bae.shot("about")
                if per_cent == 200:
                    left, top, right, bottom = [n for n in mouse.panels.once() if n[0] == number][0][1:]
                    mouse.hand.wheel(((left + right) / 2, U.GetSystemMetrics(1) / 2), -12); time.sleep(2); bae.shot("about, further down")
                if per_cent == 100:
                    mouse.hand.click(mouse.middle(f"^{number}$")); time.sleep(1); bae.shot("copied")
                    results.add(ps("Get-Clipboard").strip() == "1141870662", "the group's number is copied: " + ps("Get-Clipboard").strip()[:60])
                    mouse.hand.click(mouse.middle(f"^{report.replace('.', '[.]')}$"))
                    lines = until(lambda: [l for l in ps("(Get-CimInstance Win32_Process -Filter \"name='msedge.exe'\").CommandLine").splitlines() if "issues/new" in l], 60, "browser with the report")
                    print("browser:", lines and lines[0][:1500], flush=True); results.add(bool(lines) and "body=" in lines[0], "the browser gets the report")
                    ps("Stop-Process -Name msedge -Force -ErrorAction SilentlyContinue")
                bae.process.kill(); bae.process.wait(); time.sleep(1)
    finally:
        scale(before)
    sys.exit(bool(results.failed))


main()
