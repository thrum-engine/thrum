"""Time the water journeys without the capture tap. See docs/CAPTURE.md."""
import argparse
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import tempfile

import paired_timing
import player_routes
import player_sdk
from capture_weather import ROOT, scene_variables
from play_catalog import cargo_environment
from visual_battery import schedule, digest


def controls(shot, extent, rate):
    """Sample panel inputs at the requested display rate. The world still runs at 60 Hz."""
    n = shot['seconds'] * rate + 1
    passage = shot['passage']
    if passage in player_sdk.GAMES:
        game, scene, _ = player_sdk.GAMES[passage]
        return dict(game=game, scene=scene, passage=passage, extent=extent, measure_hz=rate, frames=n)
    if passage in player_routes.ROUTES:
        track = player_routes.replay(argparse.Namespace(**shot, fps=rate, quality='high', full=False))
    elif passage == 'tower.pair.at1450':
        track = dict(game='water-scene', passage=passage, route=f'?passage={passage}&quality=high',
                     edits=[{} for _ in range(n)])
    else:
        raise ValueError(f'no clock for {passage}')
    # Step is required by the ordinary movie reader. Measurement uses elapsed time
    # instead so that e.g. 40 frames span exactly 60 ticks.
    return track | dict(extent=extent, step=1, measure_hz=rate, frames=n)


def build(folder):
    commit = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip()
    if subprocess.check_output(['git', 'status', '--porcelain'], cwd=ROOT):
        raise ValueError('time a clean revision')
    programs = ['water-scene', 'weather-battery', 'thrum-cook', 'thrum-bench']
    subprocess.run(['cargo', 'play', '--check'], cwd=ROOT/'examples/weather-battery',
                   env=cargo_environment(), check=True)
    subprocess.run(['./dev', 'cargo', 'build', '--locked', '--offline', '--release',
                    *(arg for name in programs for arg in ('-p', name))], cwd=ROOT, check=True)
    target = Path(os.environ.get('CARGO_TARGET_DIR', ROOT/'target')) / 'release'
    folder.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=folder.parent) as tmp:
        stage = Path(tmp)/'programs'
        stage.mkdir()
        for name in programs:
            os.link(target/name, stage/name)
        (stage/'checked-rules').symlink_to(target.parent/'checked-rules', target_is_directory=True)
        subprocess.run([stage/'thrum-cook', 'cook', ROOT/'tests/water/assets', stage/'store'], check=True)
        (stage/'commit').write_text(commit + '\n')
        stage.rename(folder)


def launcher(folder, directory, plan, name):
    command = [str(folder/plan['game'])]
    env = {'THRUM_REQUIRE_GPU': '1'}
    if 'scene' in plan:
        command += ['--thrum-scene', plan['scene'], '--thrum-paired', plan['passage']]
    else:
        env.update(scene_variables(plan))
        env.update(THRUM_ASSET_STORE=str(folder/'store'), THRUM_SCENE_REPLAY=str(directory))
    return dict(name=name, build=(folder/'commit').read_text().strip(),
                command=command, variables=env, folder=str(ROOT))


def control(plan, current):
    """Same clock, terrain and actors, without the water draw. A control never earns a budget pass."""
    if plan['game'] != 'water-scene':
        raise ValueError(f"no matched control for {plan['passage']}")
    return current | dict(name='no water draw',
                          variables=current['variables'] | {'THRUM_WATER_COST_CONTROL': '1'})


def check_control(dry, wet):
    """Refuse an unsupported launcher or an earlier build that silently ignores the switch."""
    def draws_water(frame):
        return any(label.rsplit(': ', 1)[-1] in ('water surface', 'local water') for label in frame['passes'])

    if draws_water(dry) or not draws_water(wet):
        raise ValueError('expected water only in the full replay')
    if any(dry[k] != wet[k] for k in ('pose', 'output', 'drawn')):
        raise ValueError('control changed the clock or extent')


def ask(process, request):
    process.stdin.write(json.dumps(request) + '\n')
    process.stdin.flush()
    for line in process.stdout:
        if line.startswith('paired-timing '):
            reply = json.loads(line.removeprefix('paired-timing '))
            if 'failed' in reply:
                raise ValueError(reply['failed'])
            return reply
    raise RuntimeError(f'missing reply to {request}')


def take(program, request, count, *, first_only=False):
    env = {k: v for k, v in os.environ.items() if not k.startswith('THRUM_')}
    with subprocess.Popen(program['command'], cwd=ROOT, env=env | program['variables'],
                          text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as process:
        try:
            prepared = ask(process, {'prepare': request})['prepared']
            if prepared['frames'] != count:
                raise ValueError('length mismatch')
            frames = []
            for index in range(1 if first_only else count):
                frame = ask(process, {'draw': index})['finished']
                if (frame['frame'] != index or frame['output'] != request['output']
                        or any(not math.isfinite(frame[k]) or frame[k] <= 0 for k in ('cpu_ms', 'gpu_ms'))):
                    raise ValueError(f'invalid timing at frame {index}')
                frames.append(frame)
            process.stdin.write('"stop"\n')
            process.stdin.close()
            if process.wait(timeout=45):
                raise RuntimeError('timing program failed')
        finally:
            if process.poll() is None:
                process.kill()
    return dict(settings=prepared['settings'], frames=frames, load=os.getloadavg())


def percentile(values, p):
    return sorted(values)[math.ceil(len(values)*p)-1]


def summary(takes, rate):
    """Retain every sample. Repeated visits to the same moment reject transient contention."""
    groups = list(zip(*(t['frames'] for t in takes), strict=True))
    for group in groups:
        if any((row['pose'], row['drawn']) != (group[0]['pose'], group[0]['drawn']) for row in group):
            raise ValueError('replays differ in tick, phase or drawn size')
    gpu, cpu, cost = ([], [], [])
    for group in groups:
        gpu.append(statistics.median(row['gpu_ms'] for row in group))
        cpu.append(statistics.median(row['cpu_ms'] for row in group))
        # Pipelined throughput is limited by the slower side. Report both independently.
        cost.append(statistics.median(max(row['gpu_ms'], row['cpu_ms']) for row in group))
    worst = max(range(len(cost)), key=cost.__getitem__)
    windows = [statistics.mean(cost[i:i+rate]) for i in range(len(cost)-rate+1)]
    if not windows:
        raise ValueError('less than one second recorded')
    return dict(frames=len(cost), takes=len(takes), gpu_p50=statistics.median(gpu),
                gpu_p95=percentile(gpu, .95), cpu_p95=percentile(cpu, .95),
                p95=percentile(cost, .95), peak=cost[worst], peak_frame=worst,
                worst_second=max(windows), over=sum(x > 1000/rate for x in cost),
                within_budget=len(takes) >= 3 and max(max(windows), percentile(cost, .95)) <= 1000/rate)


def visit(args, shot):
    plan = controls(shot, [args.height*16//9, args.height], args.hz)
    directory = args.output / shot['id']
    directory.mkdir(parents=True, exist_ok=True)
    path = directory/'replay.json'
    if path.exists() and json.loads(path.read_text()) != plan:
        raise ValueError(f'different track in {directory}')
    path.write_text(json.dumps(plan))
    current = launcher(args.build, directory, plan, 'current')
    request = dict(walk=plan['passage'], output=plan['extent'], scale_percent=100,
                   frames=plan['frames'], measure_hz=args.hz)
    if args.before or args.water_cost:
        if 'scene' in plan:
            raise ValueError('use paired_timing for SDK comparisons with its standard clock')
        before = control(plan, current) if args.water_cost else launcher(args.before, directory, plan, 'before')
        if args.water_cost:
            check_control(*(take(arm, request, plan['frames'], first_only=True)['frames'][0]
                            for arm in (before, current)))
        benchmark = dict(versions=[before, current], walk=request, resolve_ms=0.25, seconds=180)
        report = paired_timing.run_pairs(args.build/'thrum-bench', benchmark, directory/'pairs')
        print(shot['id'], report['finding'], flush=True)
        return
    records = []
    for i in range(args.repeats):
        file = directory/f'run-{i}.json'
        if file.exists():
            record = json.loads(file.read_text())
            if (record['build'], record['track']) != (current['build'], digest(plan)):
                raise ValueError('stale measurements')
        else:
            record = take(current, request, plan['frames'])
            record.update(build=current['build'], track=digest(plan))
            with tempfile.NamedTemporaryFile(mode='w', dir=directory, delete=False) as out:
                json.dump(record, out, separators=(',', ':'), allow_nan=False)
            Path(out.name).replace(file)
        records.append(record)
    result = summary(records, args.hz)
    (directory/'summary.json').write_text(json.dumps(result, indent=2)+'\n')
    print(shot['id'], json.dumps(result), flush=True)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('build', type=Path, help='fresh folder under tmp for the release programs, or reuse it')
    parser.add_argument('output', type=Path)
    parser.add_argument('--build-only', action='store_true', help='prepare programs without opening a device')
    parser.add_argument('--hz', type=int, default=30)
    parser.add_argument('--height', type=int, default=1080, choices=(540, 720, 1080, 1440))
    parser.add_argument('--repeats', type=int, default=3)
    parser.add_argument('--only', action='append', choices=[s['id'] for s in schedule('water')])
    comparisons = parser.add_mutually_exclusive_group()
    comparisons.add_argument('--before', type=Path, help='alternate with an earlier build of the same selected track')
    comparisons.add_argument('--water-cost', action='store_true',
                             help='pair a water-scene track with the same inputs and no water draw')
    args = parser.parse_args()
    args.build, args.output = args.build.resolve(), args.output.resolve()
    if not args.build.is_relative_to(ROOT/'tmp'):
        parser.error('keep the timing programs under tmp/')
    if args.before:
        args.before = args.before.resolve()
    if not 1 <= args.hz <= 240 or not 1 <= args.repeats <= 20 or ((args.before or args.water_cost) and not args.only):
        parser.error('use 1–240 Hz, 1–20 repetitions and select a journey for paired comparisons')
    if not (args.build/'commit').exists():
        build(args.build)
    if args.build_only:
        return
    revision = (args.build/'commit').read_text().strip()
    if revision != subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip():
        parser.error('use the build from the current revision, or pass an old one with --before')
    chosen = [s for s in schedule('water') if not args.only or s['id'] in args.only]
    results = {}
    for shot in chosen:
        results[shot['id']] = visit(args, shot)
    if not args.only:
        data = dict(hz=args.hz, height=args.height, build=(args.build/'commit').read_text().strip(),
                    journeys=results, within_budget=all(r['within_budget'] for r in results.values()))
        (args.output/'budget.json').write_text(json.dumps(data, indent=2)+'\n')
        print('All journeys within budget:', data['within_budget'])


if __name__ == '__main__':
    main()
