#!/usr/bin/env python3
"""Copy libmpv and every Homebrew dylib it needs into <dest>, with install
names rewritten to @loader_path so the .app runs without Homebrew."""
import os, re, shutil, subprocess, sys

SYSTEM = ("/usr/lib/", "/System/")
BREW = ("/opt/homebrew/", "/usr/local/")

def deps(path):
    out = subprocess.check_output(["otool", "-L", path], text=True).splitlines()[1:]
    return [l.strip().split(" (")[0] for l in out]

def rpaths(path):
    out = subprocess.check_output(["otool", "-l", path], text=True)
    return re.findall(r"cmd LC_RPATH\n\s+cmdsize \d+\n\s+path (\S+)", out)

def resolve(dep, owner):
    if dep.startswith(SYSTEM):
        return None
    if dep.startswith("@loader_path/"):
        return os.path.realpath(os.path.join(os.path.dirname(owner), dep[13:]))
    if dep.startswith("@rpath/"):
        name = dep[7:]
        for rp in rpaths(owner) + ["/opt/homebrew/lib"]:
            rp = rp.replace("@loader_path", os.path.dirname(owner))
            cand = os.path.join(rp, name)
            if os.path.exists(cand):
                return os.path.realpath(cand)
        raise SystemExit(f"cannot resolve {dep} for {owner}")
    if dep.startswith(BREW):
        return os.path.realpath(dep)
    if dep.startswith("@"):
        raise SystemExit(f"unhandled {dep} in {owner}")
    return None

def main(root, dest):
    os.makedirs(dest, exist_ok=True)
    seen = {}            # real source path -> bundled name
    todo = [os.path.realpath(root)]
    while todo:
        src = todo.pop()
        if src in seen:
            continue
        name = os.path.basename(src)
        seen[src] = name
        shutil.copy2(src, os.path.join(dest, name))
        os.chmod(os.path.join(dest, name), 0o755)
        for d in deps(src):
            r = resolve(d, src)
            if r and r not in seen:
                todo.append(r)
    # the entry point keeps the name the app asks for
    for src, name in seen.items():
        out = os.path.join(dest, name)
        subprocess.check_call(["install_name_tool", "-id", f"@loader_path/{name}", out],
                              stderr=subprocess.DEVNULL)
        for d in deps(src):
            r = resolve(d, src)
            if r:
                subprocess.check_call(["install_name_tool", "-change", d, f"@loader_path/{seen[r]}", out],
                                      stderr=subprocess.DEVNULL)
    main_name = seen[os.path.realpath(root)]
    if main_name != "libmpv.2.dylib":
        shutil.copy2(os.path.join(dest, main_name), os.path.join(dest, "libmpv.2.dylib"))
    print(f"bundled {len(seen)} libraries into {dest}")

main(sys.argv[1], sys.argv[2])
