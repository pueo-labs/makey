"""Run by `makey make`, never on the Pi: checks or runs the program in software/.

  harness.py lint DIR SCRATCH MODULES    prints one JSON list of problems
  harness.py run  DIR SCRATCH            the 20 second test run

The program belongs to a person, or to whoever they got it from, so this first
gives up most of its rights: no network, no reading outside the program and the
system's own files, no writing or changing anything outside SCRATCH.
"""
import ast
import ctypes
import json
import os
import platform
import resource
import runpy
import struct
import sys

LIBC = ctypes.CDLL(None, use_errno=True)


# socket, io_uring_setup (which can go round the others), and what Landlock leaves
# open: changing the rights, owner, dates and labels of any file you own.
REFUSED = {
    "x86_64": (0xC000003E, [41, 90, 91, 92, 93, 94, 132, 188, 189, 190, 197, 198, 199, 235, 260, 261, 268, 280]),
    "aarch64": (0xC00000B7, [198, 5, 6, 7, 14, 15, 16, 52, 53, 54, 55, 88]),
}
REFUSED_ON_BOTH = [425, 452, 463, 466, 469]


def no_sockets():
    """A seccomp filter that refuses network sockets and changes to file details."""
    arch, calls = REFUSED[platform.machine()]
    calls = calls + REFUSED_ON_BOTH
    load, equal, above, ret = 0x20, 0x15, 0x35, 0x06
    deny, allow = 0x00050000 | 13, 0x7FFF0000
    n = len(calls)
    steps = [
        (load, 0, 0, 4),
        (equal, 0, n + 3, arch),
        (load, 0, 0, 0),
        (above, n + 1, 0, 0x40000000),
        *((equal, n - i, 0, call) for i, call in enumerate(calls)),
        (ret, 0, 0, allow),
        (ret, 0, 0, deny),
    ]
    code = ctypes.create_string_buffer(b"".join(struct.pack("HBBI", *s) for s in steps))
    program = struct.pack("HxxxxxxQ", len(steps), ctypes.addressof(code))
    return LIBC.prctl(22, 2, program, 0, 0) == 0


def files_only(read, write):
    """A Landlock rule set: read and run `read`, also change `write`, nothing else."""
    call = LIBC.syscall
    version = call(444, None, 0, 1)
    if version < 1:
        return False
    every = (1 << (13 if version < 2 else 14 if version < 3 else 15 if version < 5 else 16)) - 1
    # Later versions also cover TCP, and signals to other programs.
    parts = [every] + ([3] if version >= 4 else []) + ([3] if version >= 6 else [])
    rules = struct.pack(f"{len(parts)}Q", *parts)
    handle = call(444, rules, len(rules), 0)
    if handle < 0:
        return False
    look = 1 << 0 | 1 << 2 | 1 << 3  # run, read a file, list a folder
    file_rights = 1 << 0 | 1 << 1 | 1 << 2 | 1 << 14 | 1 << 15
    for path, rights in [(p, look) for p in read] + [(p, every) for p in write]:
        try:
            fd = os.open(path, os.O_PATH | os.O_CLOEXEC)
        except OSError:
            continue
        if not os.path.isdir(path):
            rights &= file_rights
        added = call(445, handle, 1, struct.pack("=Qi", rights & every, fd), 0)
        os.close(fd)
        if added != 0:
            return False
    done = call(446, handle, 0) == 0
    os.close(handle)
    return done


def confine(folder, scratch):
    """True if the limits are in place."""
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    resource.setrlimit(resource.RLIMIT_FSIZE, (16 << 20, 16 << 20))
    resource.setrlimit(resource.RLIMIT_AS, (4 << 30, 4 << 30))
    system = ["/usr", "/lib", "/lib64", "/etc", "/dev/urandom", "/dev/zero", "/proc/self"]
    python = {sys.prefix, sys.base_prefix, os.path.dirname(os.path.realpath(sys.executable))}
    try:
        return (
            LIBC.prctl(38, 1, 0, 0, 0) == 0  # no_new_privs, which the next two need
            and files_only([*system, *python, folder], [scratch, "/dev/null"])
            and no_sockets()
        )
    except (KeyError, OSError, AttributeError):
        return False


# --- Checks that need no running --------------------------------------------


def python_files(folder):
    for at, dirs, files in os.walk(folder):
        dirs[:] = sorted(d for d in dirs if not d.startswith(".") and d != "__pycache__")
        yield from (os.path.join(at, f) for f in sorted(files) if f.endswith(".py"))


def forgotten_globals(tree, name):
    """`count += 1` in a function, when count belongs to the whole file."""
    at_top = {
        n.id
        for stmt in tree.body
        if isinstance(stmt, (ast.Assign, ast.AnnAssign, ast.AugAssign))
        for n in ast.walk(stmt)
        if isinstance(n, ast.Name) and isinstance(n.ctx, ast.Store)
    }
    for f in ast.walk(tree):
        if not isinstance(f, (ast.FunctionDef, ast.AsyncFunctionDef)):
            continue
        inside = list(ast.walk(f))
        declared = {n for s in inside if isinstance(s, (ast.Global, ast.Nonlocal)) for n in s.names}
        stored = {}
        for n in inside:
            if isinstance(n, ast.Name) and isinstance(n.ctx, ast.Store):
                stored.setdefault(n.id, n.lineno)
        added = {s.target.id: s.lineno for s in inside if isinstance(s, ast.AugAssign) and isinstance(s.target, ast.Name)}
        for var, line in added.items():
            if var in at_top and var not in declared and stored[var] == line:
                yield f"{name}:{line}: '{var}' is changed here, so {f.name}() needs the line: global {var}"


def lint(folder, known_modules):
    from pyflakes import checker, messages

    problems, trees = [], {}
    for path in python_files(folder):
        name = os.path.relpath(path, folder)
        try:
            with open(path, "rb") as f:
                source = f.read()
            compile(source, name, "exec", dont_inherit=True)
            trees[name] = ast.parse(source, name)
        except (SyntaxError, ValueError) as e:
            problems.append(f"{name}:{getattr(e, 'lineno', None) or 1}: {getattr(e, 'msg', None) or e}")
    if problems:
        return problems  # the rest would only repeat it
    generated = ("main.py", "hardware.py", "makey_parts" + os.sep)
    sys.path.insert(0, folder)
    import hardware

    parts = {name: part for name, _, part in hardware.PARTS}
    local = {n.split(os.sep)[0].removesuffix(".py") for n in trees}
    allowed = set(sys.stdlib_module_names) | local | set(known_modules)
    extra = os.path.join(folder, "my-requirements.txt")
    if os.path.exists(extra) and os.path.getsize(extra):
        allowed = None
    wrong = (
        messages.UndefinedName, messages.UndefinedLocal, messages.UndefinedExport,
        messages.ReturnOutsideFunction, messages.ContinueOutsideLoop, messages.BreakOutsideLoop,
        messages.StringDotFormatMissingArgument, messages.PercentFormatMissingArgument,
    )
    for name, tree in trees.items():
        if name.startswith(generated):
            continue
        for m in checker.Checker(tree, name).messages:
            if isinstance(m, messages.ImportStarUsage):
                if m.message_args[0] not in hardware.__all__:
                    problems.append(f"{name}:{m.lineno}: '{m.message_args[0]}' is not defined")
            elif isinstance(m, wrong):
                problems.append(f"{name}:{m.lineno}: {m.message % m.message_args}")
        problems += forgotten_globals(tree, name)
        nodes = list(ast.walk(tree))
        rebound = {n.id for n in nodes if isinstance(n, ast.Name) and isinstance(n.ctx, ast.Store)}
        rebound |= {n.arg for n in nodes if isinstance(n, ast.arg)}
        for n in nodes:
            if isinstance(n, ast.Attribute) and isinstance(n.value, ast.Name):
                part = n.value.id
                if part in parts and part not in rebound and not hasattr(parts[part], n.attr):
                    has = ", ".join(a for a in dir(parts[part]) if a[0] != "_" and a not in HIDDEN)
                    problems.append(f"{name}:{n.lineno}: '{part}' has no '{n.attr}'. It has: {has}")
            names = []
            if isinstance(n, ast.Import):
                names = [a.name for a in n.names]
            elif isinstance(n, ast.ImportFrom) and not n.level:
                names = [n.module]
            for full in names:
                top = full.split(".")[0]
                if allowed is not None and top not in allowed:
                    problems.append(
                        f"{name}:{n.lineno}: '{top}' is not part of Python or this project. "
                        "Put the package that has it in software/my-requirements.txt"
                    )
    app = trees.get("app.py")
    if app and not any(isinstance(s, ast.FunctionDef) and s.name == "app_loop" for s in app.body):
        problems.append("app.py:1: there is no app_loop()")
    return problems


# What the runner uses; not worth suggesting to someone who mistyped a field.
HIDDEN = {
    "address", "attempt", "begin", "end", "forget", "label", "name", "pin", "report",
    "simulate", "start", "stop", "tick", "update",
}


def main():
    mode, folder, scratch = sys.argv[1:4]
    folder = os.path.realpath(folder)
    limited = confine(folder, os.path.realpath(scratch))
    os.chdir(folder)
    if mode == "lint":
        print(json.dumps(lint(folder, json.loads(sys.argv[4]))))
        return
    print(f"MAKEY CONFINED {'yes' if limited else 'no'}", flush=True)
    sys.path.insert(0, folder)
    sys.argv = ["main.py", "--simulate"]
    runpy.run_path(os.path.join(folder, "main.py"), run_name="__main__")


if __name__ == "__main__":
    main()
