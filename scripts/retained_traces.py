"""The same retained runs must be readable before a quick check and before a device run."""
import re


def read(path, sizes):
    """Match one timeline fold to each registered size. The runner owns checkpoint cadence."""
    ticks = dict(sizes)
    if not ticks or len(ticks) != len(sizes):
        raise ValueError(f"{path}: expected distinct registered sizes")
    records = {count: {"ticks": length, "checkpoints": [], "slice": []} for count, length in sizes}
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if line.startswith("#") or not line.strip():
            continue
        try:
            kind, count, tick, digest = line.split()
            count, tick = int(count), int(tick)
        except ValueError as error:
            raise ValueError(f"{path}:{number}: expected a kind, size, tick and digest") from error
        site = f"{path}:{number}: size {count}, tick {tick}"
        if count not in ticks or not 1 <= tick <= ticks[count] or not re.fullmatch("[0-9a-f]{16}", digest):
            raise ValueError(f"{site}: unregistered size, invalid tick or invalid digest")
        record = records[count]
        points = record["checkpoints"]
        if kind == "fold" and "fold" not in record and tick == ticks[count]:
            record["fold"] = digest
        elif kind == "checkpoint" and (not points or points[-1][0] < tick):
            points.append([tick, digest])
        elif kind == "slice" and tick == len(record["slice"]) + 1:
            record["slice"].append(digest)
        else:
            raise ValueError(f"{site}: unexpected, duplicate or out of order {kind} row")
    for count, record in records.items():
        if "fold" not in record or not record["checkpoints"]:
            raise ValueError(f"{path}: size {count} needs a fold at tick {ticks[count]} and checkpoints")
        for tick, digest in record["checkpoints"]:
            if tick <= len(record["slice"]) and record["slice"][tick - 1] != digest:
                raise ValueError(f"{path}: size {count}, tick {tick}: slice differs from checkpoint")
    return records


def check(root, packages, paths=None):
    """Use the declared paths, including deletions, without naming games or running a target."""
    errors = []
    for package in packages.values():
        if not (config := package.get("conformance")):
            continue
        for trace in config["traces"]:
            relative = trace["retained"]
            if paths is not None and relative not in paths:
                continue
            try:
                read(root / relative, config["sizes"])
            except (OSError, ValueError) as error:
                errors.append(str(error))
    return errors
