"""One file inventory for compiler checks, shape rules and exported source trees."""
import os
import subprocess


def git(root, *args):
    return subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True)


def owns_history(root):
    # A linked worktree has a .git file. An exported tree or test fixture has neither form.
    return (root / ".git").exists()


def files_in(root):
    if owns_history(root):
        result = git(root, "ls-files", "-co", "--exclude-standard", "-z")
        if result.returncode:
            raise ValueError(f"cannot inventory Git files: {result.stderr.strip()}")
        prefix = os.fspath(root) + os.sep
        return sorted({p for p in result.stdout.split("\0") if p and os.path.isfile(prefix + p)})
    paths = []
    for folder, dirs, names in os.walk(root):
        dirs[:] = [n for n in dirs if n not in {".git", "target", "target.noindex", "tmp", "__pycache__"}]
        prefix = os.path.relpath(folder, root)
        prefix = "" if prefix == "." else prefix.replace(os.sep, "/") + "/"
        paths.extend(prefix + n for n in names)
    return sorted(paths)
