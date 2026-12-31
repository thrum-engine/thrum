"""Rain, storm, boat, mirror and showcase-quality water cost helpers."""
import json
import math
import os
from pathlib import Path
import statistics
import tempfile

import water_review
from water_cost_core import *  # noqa: F403 -- core water cost measurements and paths

def rain_yard_cost(action):
    output = ROOT / 'tmp/puddles-wp3/cost-current'
    store = output / 'store'
    output.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, THRUM_WATER_RAIN='calm', THRUM_WATER_PROOF='rain-puddles-cost',
               THRUM_WATER_OUTPUT=str(output), THRUM_ASSET_STORE=str(store), THRUM_REQUIRE_GPU='1')
    run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--',
         'cook', 'tests/water/assets', str(store)])
    run(['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
         '--test', 'it', 'proof_gpu::'], env=env)
    data = json.loads((output / 'rain-puddles-cost.json').read_text())
    data['commit'] = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    data['load'] = run(['uptime'], capture_output=True, text=True).stdout.strip()
    data['host'] = platform.platform()
    baseline = water_review.prior(RECORDS['island'])
    data['island_record'] = {'path': str(RECORDS['island'].relative_to(ROOT)),
                             'commit': baseline['commit'], 'summary': baseline['summary']}
    prior = {(row['water'], row['tick_frame']): row for row in baseline['summary']}
    for fill in data['fills']:
        bare, water = fill['arms']
        fill['yard_pixels'] = water['reactive_pixels'] - bare['reactive_pixels']
        fill['summary'] = []
        for arm in fill['arms']:
            for tick in (False, True):
                frames = [row for row in arm['frames'] if row['tick_frame'] == tick]
                submitted = frames
                frames = timed_frames(submitted)
                old = prior[arm['water'], tick]
                passes = {key: statistics.median(row['passes_ms'][key] for row in frames
                                                  if key in row['passes_ms'])
                          for key in sorted(set().union(*(row['passes_ms'] for row in frames)))}
                gpu_ms = statistics.median(row['gpu_ms'] for row in frames)
                upper = statistics.median(row['completion_upper_ms'] for row in submitted)
                largest = max(passes, key=passes.get)
                investigation = timestamp_gaps(submitted)
                if max(gpu_ms, upper) > 1000 / 120:
                    investigation.append(dict(wire='120 Hz interval', largest_pass=largest))
                if gpu_ms >= old['gpu_ms'] * 1.25 > 0:
                    investigation.append(dict(wire='25% over island', island_ms=old['gpu_ms']))
                fill['summary'].append({'water': arm['water'], 'tick_frame': tick, 'gpu_ms': gpu_ms,
                                        'completion_upper_ms': upper, 'passes_ms': passes,
                                        'investigations': investigation})
    validate_rain_yard(data)
    if action == 'record':
        path = ROOT / '.evidence/PUDDLES/WP3/yard-water-cost.json'
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(data, indent=2) + '\n')
    else:
        path = RECORDS['rain-puddles']
        validate_rain_yard(water_review.prior(path))
    return data


def validate_rain_yard(data):
    assert data['target'] == 'mac-metal' and data['extent'] == [2560, 1440] and data['capture'] is False
    assert data['commit'] and data['load'] and data['island_record']['summary']
    assert [fill['name'] for fill in data['fills']] == ['first', 'separate', 'brim']
    assert data['dry_vertices'] == [0, 0]
    counts = [fill['arms'][1]['vertices'] for fill in data['fills']]
    assert 0 < counts[0] < counts[1] < counts[2] < 128_000
    for fill in data['fills']:
        bare, water = fill['arms']
        assert not bare['water'] and water['water'] and fill['yard_pixels'] > 0
        assert not bare['vertices'] and not bare['hollows_bytes']
        assert water['vertices'] > 0 and water['hollows_bytes'] > 0 and water['levels'] == bare['levels']
        assert len(fill['summary']) == 4
        assert all(row['gpu_ms'] > 0 and row['passes_ms'] for row in fill['summary'])


def rain_rings_cost(action):
    output = ROOT / 'tmp/puddles-wp4/cost'
    output.mkdir(parents=True, exist_ok=True)
    store = output / 'store'
    env = dict(os.environ, THRUM_WATER_PROOF='rain-rings-cost',
               THRUM_WATER_OUTPUT=str(output), THRUM_ASSET_STORE=str(store), THRUM_REQUIRE_GPU='1')
    run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--',
         'cook', 'tests/water/assets', str(store)])
    run(['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
         '--test', 'it', 'proof_gpu::'], env=env)
    data = json.loads((output / 'rain-rings-cost.json').read_text())
    prior_path = RECORDS['rain-puddles']
    prior = water_review.prior(prior_path)
    data['commit'] = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    data['load'] = run(['uptime'], capture_output=True, text=True).stdout.strip()
    data['host'] = platform.platform()
    data['wp3'] = {'path': str(prior_path.relative_to(ROOT)), 'commit': prior['commit'],
                   'brim': prior['fills'][-1]['summary']}
    controls = {}
    for arm in data['arms']:
        for view in arm['views']:
            summary = []
            for tick in (False, True):
                frames = [row for row in view['frames'] if row['tick_frame'] == tick]
                submitted = frames
                frames = timed_frames(submitted)
                passes = {name.split(': ')[-1]: statistics.median(row['passes_ms'][name] for row in frames
                                                                  if name in row['passes_ms'])
                          for name in sorted(set().union(*(row['passes_ms'] for row in frames)))}
                gpu = statistics.median(row['gpu_ms'] for row in frames)
                upper = statistics.median(row['completion_upper_ms'] for row in submitted)
                upload = statistics.median(row['upload_cpu_ms'] for row in submitted)
                key = (view['name'], tick)
                investigations = timestamp_gaps(submitted)
                if max(gpu, upper) > 1000 / 120:
                    largest = max(passes, key=passes.get)
                    investigations.append(dict(wire='120 Hz interval', largest_pass=largest))
                if arm['rings']:
                    control = controls[key]
                    rain_ms = sum(value for name, value in passes.items() if name.startswith('rain '))
                    investigations.append(dict(wire='rain dispatch and mips', rain_ms=rain_ms, control_upload_ms=control['upload_cpu_ms']))
                    for name, previous in control['passes_ms'].items():
                        if passes.get(name, 0) >= 1.25 * previous > 0:
                            investigations.append(dict(wire='25% over control', pass_name=name, previous_ms=previous))
                row = {'tick_frame': tick, 'gpu_ms': gpu, 'completion_upper_ms': upper,
                       'upload_cpu_ms': upload, 'passes_ms': passes, 'investigations': investigations}
                if arm['water'] and not arm['rings']:
                    controls[key] = row
                summary.append(row)
            view['summary'] = summary
    for row, investigations in rain_brim_investigations(data):
        row['investigations'].extend(investigations)
    summarize_fleet(data['fleet'])
    validate_rain_rings(data)
    evidence = ROOT / '.evidence/PUDDLES/WP4/rain-rings-cost.json'
    evidence.parent.mkdir(parents=True, exist_ok=True)
    evidence.write_text(json.dumps(data, indent=2) + '\n')
    if action == 'check':
        validate_rain_rings(water_review.prior(RECORDS['rain-rings']))
    return data


def rain_brim_investigations(data):
    """Compare like-sized yard views at matching frame kinds and water settings."""
    prior = {(row['water'], row['tick_frame']): row for row in data['wp3']['brim']}
    yard = {(arm['water'], arm['rings']): arm['views'][0]['summary'] for arm in data['arms']}
    for (water, rings), rows in yard.items():
        for row, control in zip(rows, yard[water, False], strict=True):
            old = prior[water, row['tick_frame']]
            investigations = []
            for name, previous in old['passes_ms'].items():
                current = row['passes_ms'].get(name, 0)
                if previous <= 0 or current < 1.25 * previous:
                    continue
                dry_band_ms = control['passes_ms'][name]
                investigations.append(dict(wire='25% over WP3', pass_name=name, previous_ms=previous, control_ms=dry_band_ms))
            yield row, investigations


def summarize_fleet(fleet):
    dry, wet = fleet['arms']
    for arm in (dry, wet):
        times = arm['drain_ns']
        arm['median_ns'] = statistics.median(times)
        arm['max_ns'] = max(times)
        arm['investigations'] = []
    for tick, elapsed in enumerate(wet['drain_ns']):
        if elapsed <= fleet['step_ns'] / 10:
            continue
        wet['investigations'].append(dict(wire='drain over tenth of tick', tick=tick + 2, elapsed_ns=elapsed, dry_ns=dry['drain_ns'][tick]))


def validate_rain_rings(data):
    assert data['target'] == 'mac-metal' and data['extent'] == [2560, 1440]
    assert data['capture'] is False and data['rate_mm_h'] == 50
    assert data['commit'] and data['load'] and data['wp3']['brim']
    assert [(arm['water'], arm['rings']) for arm in data['arms']] == [
        (False, False), (True, False), (True, True)]
    assert len({tuple(arm['fills'][-1]['levels']) for arm in data['arms']}) == 1
    for arm in data['arms']:
        assert len(arm['fills']) >= 3
        assert any(row['label_ms'] > 0 for row in arm['fills']) == arm['water']
        assert [view['name'] for view in arm['views']] == ['yard', 'lake']
        assert bool(arm['resources']) == arm['water']
        for view in arm['views']:
            assert [row['tick_frame'] for row in view['summary']] == [False, True]
            for row in view['summary']:
                passes = row['passes_ms']
                assert row['gpu_ms'] > 0 and passes
                assert ('water surface' in passes) == arm['water']
                assert ('rain bands' in passes) == arm['rings']
                if arm['rings'] or max(row['gpu_ms'], row['completion_upper_ms']) > 1000 / 120:
                    assert row['investigations']
    fleet = data['fleet']
    assert fleet['stations'] == 54 and fleet['step_ns'] == 16_666_667
    assert fleet['footprint_prepare_ms'] > 0
    dry, wet = fleet['arms']
    assert [dry['rate_mm_h'], wet['rate_mm_h']] == [0, 50]
    assert len(dry['drain_ns']) == len(wet['drain_ns']) >= 60
    for arm in (dry, wet):
        assert min(arm['drain_ns']) > 0
        assert arm['median_ns'] == statistics.median(arm['drain_ns'])
        assert arm['max_ns'] == max(arm['drain_ns'])
    crossings = sum(elapsed > fleet['step_ns'] / 10 for elapsed in wet['drain_ns'])
    assert len(wet['investigations']) == crossings
    for row, investigations in rain_brim_investigations(data):
        if 'historical_investigation_author' not in data:
            assert all(entry in row['investigations'] for entry in investigations)


def compare_footfall_cost(row, control, comparison, fine=False):
    passes = row['passes_ms']
    investigations = row['investigations']
    row.setdefault('comparisons', {})[comparison] = {
        'gpu_ms_delta': row['gpu_ms'] - control['gpu_ms'],
        'completion_upper_ms_delta': row['completion_upper_ms'] - control['completion_upper_ms'],
        'added_passes_ms': {name: duration for name, duration in passes.items()
                            if name not in control['passes_ms']},
    }
    for name, old in control['passes_ms'].items():
        new = passes.get(name, 0)
        if old > 0 and new >= old * 1.25:
            investigations.append(dict(wire='25% over paired pass', comparison=comparison, pass_name=name, control_ms=old))
    if fine and row['tick_frame'] and row['labelling_cpu_ms'] > max(0.05, control['labelling_cpu_ms'] * 1.25):
        investigations.append(dict(wire='labelling CPU', comparison=comparison, control_ms=control['labelling_cpu_ms']))


def boat_timing(rows, wet, tick, location):
    group = [f for f in rows if f['tick_frame'] == tick]
    assert len(group) == 12
    timed = timed_frames(group)
    # Inserting rain shifts the outer effect indices, including the two
    # cloud passes. Retain the nested producer name. Never conflate passes.
    labelled = []
    for row in timed:
        by_pass = {re.sub(r'^effect (?:after )?\d+: ', '', key): ms
                   for key, ms in row['passes_ms'].items()}
        assert len(by_pass) == len(row['passes_ms'])
        labelled.append(by_pass)
    names = set().union(*labelled)
    passes = {name: statistics.median(row[name] for row in labelled if name in row)
              for name in sorted(names)}
    for suffix in ('rain streaks', 'rain bands'):
        assert any(p.endswith(suffix) for p in passes) == wet, (location, suffix, wet)
    assert any(p.endswith('water surface') for p in passes)
    cpu = ['completion_upper_ms', 'cpu_wall_ms', 'render_cpu_ms', 'tick_cpu_ms', 'upload_cpu_ms']
    summary = {k: statistics.median(row[k] for row in group) for k in cpu}
    for key in ['gpu_ms', 'whole_timed_gpu_ms']:
        summary[key] = statistics.median(row[key] for row in timed)
    assert all(math.isfinite(v) and v >= 0 for v in [*summary.values(), *passes.values()])
    assert (summary['tick_cpu_ms'] > 0) == tick
    return dict(summary, tick_frame=tick, passes_ms=passes,
                investigations=timestamp_gaps(group, wet=wet, tick=tick, view=location))


def investigate_boat_pair(dry, wet):
    for arm in [dry, wet]:
        flags = arm['investigations']
        if max(arm['whole_timed_gpu_ms'], arm['completion_upper_ms']) > 1000 / 120:
            flags.append(dict(wire='120 Hz interval', completion_ms=arm['completion_upper_ms'],
                              tick_ms=arm['tick_cpu_ms'], preparation_ms=arm['render_cpu_ms'],
                              span_ms=arm['whole_timed_gpu_ms'], largest_passes_ms=sorted(
                                  arm['passes_ms'].items(), key=lambda p: -p[1])[:4]))
    deltas = {key: value - dry['passes_ms'].get(key, 0)
              for key, value in wet['passes_ms'].items()}
    top = sorted(deltas.items(), key=lambda p: -p[1])[:4]
    for key in ['whole_timed_gpu_ms', 'render_cpu_ms', 'tick_cpu_ms', 'upload_cpu_ms', 'completion_upper_ms']:
        if wet[key] > 1.25 * dry[key] > 0:
            wet['investigations'].append(dict(wire='25% over dry', term=key, dry=dry[key], wet=wet[key],
                                               delta_ms=wet[key] - dry[key], largest_gpu_deltas_ms=top))
    for name in sorted(dry['passes_ms'].keys() & wet['passes_ms'].keys()):
        before, after = dry['passes_ms'][name], wet['passes_ms'][name]
        if after > 1.25 * before > 0:
            wet['investigations'].append(dict(wire='25% over dry pass', pass_name=name,
                                               dry=before, wet=after, delta_ms=after-before))


def boat_cost_pairs(take):
    assert take['target'] == 'mac-metal' and take['extent'] == [2560, 1440]
    assert take['scene'] == 'rain-moving-boat' and take['capture'] is False
    assert [p['passage'] for p in take['pairs']] == ['tower.pair.at1450', 'tower.quarter.at1450']
    for pair in take['pairs']:
        dry, wet = pair['arms']
        assert dry['wet'] is False and wet['wet'] is True
        # The water pipeline reports its texture count only for a rain
        # layout. Both forward shaders can always be inspected.
        assert dry['surface_sampled_textures'] is None
        assert 0 < wet['surface_sampled_textures'] <= min(16, wet['sampled_texture_limit'])
        for arm in (dry, wet):
            assert 0 < arm['forward_sampled_textures'] <= min(16, arm['sampled_texture_limit'])
        assert wet['forward_sampled_textures'] == dry['forward_sampled_textures'] + 1
        assert [(v['view'], v['start']) for v in dry['views']] == [('downwind', 124), ('turn', 358), ('wake', 594)]
        for control, storm in zip(dry['views'], wet['views'], strict=True):
            assert all(control[k] == storm[k] for k in ['view', 'start'])
            assert len(control['frames']) == 24
            for i, (a, b) in enumerate(zip(control['frames'], storm['frames'], strict=True)):
                assert all(a[k] == b[k] for k in ['tick', 'alpha', 'tick_frame'])
                # The eye travels with a physical boat. The lake gains
                # millimetre waves in the wet arm. Compare that sampling
                # difference separately from front identity and quality.
                assert a['front'][1:] == b['front'][1:]
                assert 0 < a['front'][0] <= 1 and 0 < b['front'][0] <= 1
                assert abs(a['front'][0] - b['front'][0]) < 1e-5
                assert math.dist(a['eye'], b['eye']) < 0.01
                assert a['tick'] == control['start'] + (i+1)//2
                assert a['front'][3] == 0 and a['front'][1] > 0
                assert not any(a['events']) and not any(a['bands'] or [])
                assert all(b['bands']) and all(n > 0 for n in b['events'][:3])
            if control['view'] != 'wake':
                assert all(any(f['events'][i] > 0 for f in storm['frames']) for i in [3, 4, 5])
            for view in (control, storm):
                view['summary'] = [boat_timing(view['frames'], view is storm, step, view['view'])
                                   for step in (False, True)]
            for a, b in zip(control['summary'], storm['summary'], strict=True):
                investigate_boat_pair(a, b)


def rain_moving_boat_cost():
    output = ROOT / 'tmp/puddles-wp11/cost'
    output.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, THRUM_WATER_PROOF='rain-moving-boat-cost',
               THRUM_WATER_OUTPUT=str(output), THRUM_WATER_QUALITY='high', THRUM_REQUIRE_GPU='1')
    start = run(['uptime'], capture_output=True, text=True).stdout.strip()
    run(['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene', '--test', 'it', 'proof_gpu::'], env=env)
    take = json.loads((output / 'rain-moving-boat-cost.json').read_text())
    take['load'] = [start, run(['uptime'], capture_output=True, text=True).stdout.strip()]
    take['commit'] = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    boat_cost_pairs(take)
    evidence = RECORDS['rain-moving-boat']
    evidence.parent.mkdir(parents=True, exist_ok=True)
    evidence.write_text(json.dumps(take, indent=2, allow_nan=False) + '\n')
    print(f"Recorded rain on both launch passages at {evidence}")
    return take


def storm_summary(arm, view, tick):
    rows = [f for f in view['frames'] if f['tick_frame'] == tick]
    assert len(rows) == 12
    timed = timed_frames(rows)
    names = set().union(*(row['passes_ms'] for row in timed))
    passes = {name.split(': ')[-1]: statistics.median(
        row['passes_ms'][name] for row in timed if name in row['passes_ms'])
        for name in sorted(names)}
    assert {'water surface', 'shore film', 'rain bands'} <= set(passes)
    assert ('rain streaks' in passes) == (arm != 'Off')
    assert all(f['cloud_streaks'] == 0 and all(f['bands']) for f in rows)
    assert all(all(n > 0 if arm != 'Off' else n == 0 for n in f['events']) for f in rows)
    cpu = ['completion_upper_ms', 'cpu_wall_ms', 'render_cpu_ms', 'tick_cpu_ms', 'upload_cpu_ms']
    medians = {k: statistics.median(row[k] for row in rows) for k in cpu}
    assert all(math.isfinite(v) and v >= 0 for v in medians.values())
    assert (medians['tick_cpu_ms'] > 0) == tick
    for k in ['gpu_ms', 'whole_timed_gpu_ms']:
        medians[k] = statistics.median(row[k] for row in timed)
    return dict(medians, tick_frame=tick, passes_ms=passes,
                investigations=timestamp_gaps(rows, arm=arm, view=view['view']))


def storm_cost_pairs(take):
    assert take['target'] == 'mac-metal' and take['extent'] == [2560, 1440]
    assert take['scene'] == 'rain-slanted-shelter' and take['capture'] is False
    assert [(a['arm'], a['level']) for a in take['arms']] == [('Off', 0), ('Medium', 2), ('Ultra', 4)]
    reference = take['arms'][0]['views']
    assert [v['view'] for v in reference] == ['eave', 'peak', 'paving', 'lake']
    for arm in take['arms']:
        for k in ['forward_sampled_textures', 'surface_sampled_textures']:
            assert 0 < arm[k] <= arm['sampled_texture_limit']
        for view, control in zip(arm['views'], reference, strict=True):
            for k in ['view', 'start', 'incident', 'puddles', 'lake', 'balance']:
                assert view[k] == control[k], f"unpaired storm {arm['arm']} {view['view']} {k}"
            assert abs(view['balance']) < 1e-9 and view['incident'] > 0
            for frame, off in zip(view['frames'], control['frames'], strict=True):
                assert all(frame[k] == off[k] for k in ['tick', 'alpha', 'bands', 'tick_frame'])
            view['summary'] = [storm_summary(arm['arm'], view, tick) for tick in (False, True)]
            for before, after in zip(control['summary'], view['summary'], strict=True):
                flags = after['investigations']
                if max(after['whole_timed_gpu_ms'], after['completion_upper_ms']) > 1000 / 120:
                    flags.append(dict(wire='120 Hz interval', largest_passes_ms=sorted(
                        after['passes_ms'].items(), key=lambda p: -p[1])[:4]))
                for term in ['whole_timed_gpu_ms', 'render_cpu_ms', 'tick_cpu_ms']:
                    if after[term] > 1.25 * before[term] > 0:
                        flags.append(dict(wire='25% over Off', term=term, control=before[term], value=after[term]))
                for name, old in before['passes_ms'].items():
                    new = after['passes_ms'][name]
                    if new > 1.25 * old > 0:
                        flags.append(dict(wire='25% over Off pass', pass_name=name, control=old, value=new))


def rain_slanted_shelter_cost():
    output = ROOT / 'tmp/puddles-wp10/cost'
    output.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, THRUM_WATER_PROOF='rain-slanted-shelter-cost',
               THRUM_WATER_OUTPUT=str(output), THRUM_WATER_RAIN='slanted-shelter',
               THRUM_WATER_QUALITY='high', THRUM_ASSET_STORE=str(output / 'store'), THRUM_REQUIRE_GPU='1')
    run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--',
         'cook', 'tests/water/assets', env['THRUM_ASSET_STORE']])
    load = run(['uptime'], capture_output=True, text=True).stdout.strip()
    run(['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
         '--test', 'it', 'proof_gpu::'], env=env)
    take = json.loads((output / 'rain-slanted-shelter-cost.json').read_text())
    take['load'] = [load, run(['uptime'], capture_output=True, text=True).stdout.strip()]
    take['commit'] = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    storm_cost_pairs(take)
    evidence = RECORDS['rain-slanted-shelter']
    evidence.parent.mkdir(parents=True, exist_ok=True)
    evidence.write_text(json.dumps(take, indent=2, allow_nan=False) + '\n')
    print(f"Recorded rain impacts on the bank at {evidence}")
    return take


def rain_all_cost():
    output = ROOT / 'tmp/puddles-wp7/cost'
    output.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, THRUM_WATER_PROOF='rain-all-cost', THRUM_WATER_OUTPUT=str(output),
               THRUM_ASSET_STORE=str(output / 'store'), THRUM_REQUIRE_GPU='1')
    run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--',
         'cook', 'tests/water/assets', env['THRUM_ASSET_STORE']])
    run(['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
         '--test', 'it', 'proof_gpu::'], env=env)
    take = json.loads((output / 'rain-all-cost.json').read_text())
    screen, all_rain = take['arms']
    assert take['target'] == 'mac-metal' and take['extent'] == [2560, 1440]
    assert take['capture'] is False and take['rain_rate_mm_h'] == 10
    assert screen['levels'] == all_rain['levels'] and all(all_rain['levels'])
    assert screen['provider'] and all_rain['provider'] and not screen['mirrors'] and all_rain['mirrors']
    assert screen['disturbance_edit'] == all_rain['disturbance_edit'] == {'rain.walk': 1, 'rain.stone_right': 1}
    assert screen['before_disturbance'] == all_rain['before_disturbance']
    assert [frame['disturbance'] for frame in screen['frames']] == [
        frame['disturbance'] for frame in all_rain['frames']], 'matched submitted disturbance'
    for arm in take['arms']:
        assert {frame['disturbance']['dropped_ticks'] for frame in arm['frames']} == {
            arm['before_disturbance']['dropped_ticks']}, (
            'no missed fine interaction ticks during the timed window')
        arm['summary'] = []
        for tick in (False, True):
            rows = [frame for frame in arm['frames'] if frame['tick_frame'] == tick]
            assert len(rows) >= 5
            submitted = rows
            rows = timed_frames(submitted)
            assert any(row['disturbance']['regions'] > 0 for row in rows), 'visible live disturbance'
            if tick:
                assert any(row['disturbance']['solves'] > 0 for row in rows), 'a submitted fine solve'
            passes = {}
            for key in set().union(*(row['passes_ms'] for row in rows)):
                passes[key.split(': ')[-1]] = statistics.median(
                    row['passes_ms'][key] for row in rows if key in row['passes_ms'])
            assert {'shore film', 'water surface', 'rain bands'} <= set(passes)
            assert ('water mirror filter' in passes) == arm['mirrors']
            arm['summary'].append({'tick_frame': tick, 'passes_ms': passes,
                                   'whole_timed_gpu_ms': statistics.median(row['whole_timed_gpu_ms'] for row in rows),
                                   'gpu_ms': statistics.median(row['gpu_ms'] for row in rows),
                                   'completion_upper_ms': statistics.median(row['completion_upper_ms'] for row in submitted),
                                   'investigations': timestamp_gaps(submitted)})
    take['investigations'] = []
    for before, after in zip(screen['summary'], all_rain['summary'], strict=True):
        for arm, row in [('screen', before), ('mirrors', after)]:
            if max(row['whole_timed_gpu_ms'], row['completion_upper_ms']) > 1000 / 120:
                highest = sorted(row['passes_ms'].items(), key=lambda entry: -entry[1])[:4]
                take['investigations'].append({'tick': row['tick_frame'], 'arm': arm,
                    'whole_timed_gpu_ms': row['whole_timed_gpu_ms'], 'completion_upper_ms': row['completion_upper_ms'],
                    'largest_passes_ms': highest,
                    'wire': '120 Hz interval'})
        if after['whole_timed_gpu_ms'] >= before['whole_timed_gpu_ms'] * 1.25 > 0:
            take['investigations'].append({'tick': after['tick_frame'], 'whole_span': True,
                'screen_ms': before['whole_timed_gpu_ms'], 'mirrors_ms': after['whole_timed_gpu_ms'],
                    'wire': '25% over screen span'})
        for name, old in before['passes_ms'].items():
            new = after['passes_ms'].get(name, 0)
            if new >= old * 1.25 > 0:
                take['investigations'].append({'tick': after['tick_frame'], 'pass': name,
                    'screen_ms': old, 'mirrors_ms': new,
                    'wire': '25% over screen pass'})
    take['commit'] = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    take['load'] = run(['uptime'], capture_output=True, text=True).stdout.strip()
    prior = RECORDS['rain-ground']
    take['wp5_recipe_repeat'] = {
        'scope': 'Screen baseline at the WP5 camera, fill, rate and extent, with the same live disturbance as the mirror arm',
        'summary': screen['summary'],
    }
    if prior.exists():
        wp5 = water_review.prior(prior)
        take['wp5_historical'] = {'path': str(prior.relative_to(ROOT)), 'commit': wp5['commit'],
                                 'summary': wp5['arms'][-1]['summary']}
    record = ROOT / '.evidence/PUDDLES/WP7/yard-cost.json'
    record.parent.mkdir(parents=True, exist_ok=True)
    record.write_text(json.dumps(take, indent=2) + '\n')
    return take


def rain_ground_cost():
    output = ROOT / 'tmp/puddles-wp5/cost'
    output.mkdir(parents=True, exist_ok=True)
    store = output / 'store'
    env = dict(os.environ, THRUM_WATER_PROOF='rain-ground-cost',
               THRUM_WATER_OUTPUT=str(output), THRUM_ASSET_STORE=str(store), THRUM_REQUIRE_GPU='1')
    run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--',
         'cook', 'tests/water/assets', str(store)])
    run(['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
         '--test', 'it', 'proof_gpu::'], env=env)
    data = json.loads((output / 'rain-ground-cost.json').read_text())
    data['commit'] = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    data['load'] = run(['uptime'], capture_output=True, text=True).stdout.strip()
    assert data['extent'] == [2560, 1440] and data['target'] == 'mac-metal'
    assert data['capture'] is False and data['rain_rate_mm_h'] == 10
    control, active = data['arms']
    assert control['provider'] is False and active['provider'] is True
    assert control['levels'] == active['levels'] and any(active['levels']), 'paired soaked water levels'
    assert active['forward_sampled_textures'] == control['forward_sampled_textures'] + 1
    for arm in data['arms']:
        assert 0 < arm['forward_sampled_textures'] <= arm['sampled_texture_limit']
        assert 0 < arm['surface_sampled_textures'] <= arm['sampled_texture_limit']
        arm['summary'] = []
        for tick_frame in (False, True):
            frames = [f for f in arm['frames'] if f['tick_frame'] == tick_frame]
            assert len(frames) >= 5
            submitted = frames
            frames = timed_frames(submitted)
            passes = {}
            for name in set().union(*(frame['passes_ms'] for frame in frames)):
                passes[name.split(': ')[-1]] = statistics.median(
                    frame['passes_ms'][name] for frame in frames if name in frame['passes_ms'])
            assert 'synthetic forward opaque' in passes, sorted(passes)
            assert ('shore film' in passes) == arm['provider']
            arm['summary'].append(dict(tick_frame=tick_frame, passes_ms=passes,
                gpu_ms=statistics.median(f['gpu_ms'] for f in frames),
                completion_upper_ms=statistics.median(f['completion_upper_ms'] for f in submitted),
                investigations=timestamp_gaps(submitted)))
    for row, baseline in zip(active['summary'], control['summary'], strict=True):
        for name in sorted(row['passes_ms'].keys() & baseline['passes_ms'].keys()):
            new = row['passes_ms'][name]
            old = baseline['passes_ms'][name]
            if new >= old * 1.25 > 0:
                observations = []
                for arm in (control, active):
                    samples = [value for frame in arm['frames'] if frame['tick_frame'] == row['tick_frame']
                               for key, value in frame['passes_ms'].items() if key.split(': ')[-1] == name]
                    observations.append({'n': len(samples), 'min_ms': min(samples), 'max_ms': max(samples)})
                row.setdefault('pass_tripwires', {})[name] = {
                    'control_ms': old, 'active_ms': new, 'observations': observations,
                    'changed_work': name in ('synthetic forward opaque', 'water gather'),
                }
                row['investigations'].append(dict(wire='25% over control', pass_name=name))
        for arm in (row, baseline):
            if max(arm['gpu_ms'], arm['completion_upper_ms']) > 1000 / 120:
                largest = max(arm['passes_ms'], key=arm['passes_ms'].get)
                arm['investigations'].append(dict(wire='120 Hz interval', largest_pass=largest))
    prior_path = RECORDS['rain-rings']
    prior = water_review.prior(prior_path)
    data['wp4'] = {'path': str(prior_path.relative_to(ROOT)), 'commit': prior['commit'],
        'yard': prior['arms'][-1]['views'][0]['summary'],
        'comparison': 'WP4 used 50 mm/h and the overhead yard view. WP5 uses 10 mm/h and an eye-height view.'}
    browser = ROOT / '.evidence/PUDDLES/WP5/chrome/run.json'
    if browser.exists():
        chrome = json.loads(browser.read_text())
        if chrome.get('passed'):
            data['chrome'] = {'layout': chrome['ground']['layout'], 'commit': chrome['commit'],
                              'wasm': chrome['wasm'], 'path': str(browser.relative_to(ROOT))}
    evidence = RECORDS['rain-ground']
    evidence.parent.mkdir(parents=True, exist_ok=True)
    evidence.write_text(json.dumps(data, indent=2) + '\n')
    return data


def rain_footfall_cost():
    output = ROOT / 'tmp/puddles-wp8/cost'
    output.mkdir(parents=True, exist_ok=True)
    store = output / 'store'
    env = dict(os.environ, THRUM_WATER_PROOF='rain-footfall-cost',
               THRUM_WATER_OUTPUT=str(output), THRUM_ASSET_STORE=str(store), THRUM_REQUIRE_GPU='1')
    run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--',
         'cook', 'tests/water/assets', str(store)])
    run(['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
         '--test', 'it', 'proof_gpu::'], env=env)
    data = json.loads((output / 'rain-footfall-cost.json').read_text())
    data['commit'] = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    data['load'] = run(['uptime'], capture_output=True, text=True).stdout.strip()
    data['host'] = platform.platform()
    wp4_file = RECORDS['rain-rings']
    wp4 = json.loads(wp4_file.read_text())
    data['wp4'] = {'path': str(wp4_file.relative_to(ROOT)), 'commit': wp4['commit'],
                   'rate_mm_h': wp4['rate_mm_h'], 'yard': wp4['arms'][-1]['views'][0]['summary'],
                   'comparison': 'WP4 used 50 mm/h and a stationary overhead camera. The matched '
                                 'WP8 arms use 10 mm/h and the moving marker at eye height.'}
    assert data['target'] == 'mac-metal' and data['extent'] == [2560, 1440]
    assert data['capture'] is False and data['rate_mm_h'] == 10
    arms = {(arm['water'], arm['fine']): arm for arm in data['arms']}
    assert list(arms) == [(False, False), (True, False), (True, True)]
    assert len(arms) == len(data['arms'])
    schedules = [[(frame['elapsed_s'], frame['tick_frame']) for frame in arm['frames']]
                 for arm in arms.values()]
    assert all(schedule == schedules[0] for schedule in schedules)
    for arm in arms.values():
        arm['summary'] = []
        for tick_frame in (False, True):
            frames = [frame for frame in arm['frames'] if frame['tick_frame'] == tick_frame]
            assert len(frames) == 24
            submitted = frames
            frames = timed_frames(submitted)
            assert all((frame['fine'] is not None) == arm['fine'] for frame in frames)
            for frame in frames:
                labels = {name.split(': ')[-1] for name in frame['passes_ms']}
                for label in ('rain bands', 'water gather', 'water surface'):
                    assert (label in labels) == arm['water']
            names = set().union(*(frame['passes_ms'] for frame in frames))
            passes = {name.split(': ')[-1]: statistics.median(
                frame['passes_ms'][name] for frame in frames if name in frame['passes_ms'])
                for name in sorted(names)}
            row = {key: statistics.median(frame[key] for frame in frames) for key in
                   ('gpu_ms', 'completion_upper_ms', 'upload_cpu_ms', 'labelling_cpu_ms')}
            row['completion_upper_ms'] = statistics.median(f['completion_upper_ms'] for f in submitted)
            row.update(tick_frame=tick_frame, passes_ms=passes, investigations=timestamp_gaps(submitted))
            if arm['fine'] and tick_frame:
                assert any(frame['fine']['regions'] > 0 and frame['fine']['solves'] > 0 for frame in frames)
                assert all(frame['fine']['steps'] <= 2 for frame in frames)
                row['fine_regions'] = sorted({frame['fine']['regions'] for frame in frames})
                row['fine_solves'] = sorted({frame['fine']['solves'] for frame in frames})
                row['fine_steps'] = sorted({frame['fine']['steps'] for frame in frames})
            investigations = row['investigations']
            if max(row['gpu_ms'], row['completion_upper_ms']) > 1000 / 120:
                largest = max(passes, key=passes.get)
                investigations.append(dict(wire='120 Hz interval', largest_pass=largest))
            arm['summary'].append(row)
    without_water, base_levels, fine_level = arms.values()
    for candidate, control, comparison in [
        (base_levels, without_water, 'water without the fine level versus water absent'),
        (fine_level, base_levels, 'fine level enabled versus disabled'),
        (fine_level, without_water, 'water with the fine level versus water absent'),
    ]:
        for row, baseline in zip(candidate['summary'], control['summary'], strict=True):
            compare_footfall_cost(row, baseline, comparison, fine=(control is base_levels))
    evidence = RECORDS['rain-footfall']
    evidence.parent.mkdir(parents=True, exist_ok=True)
    evidence.write_text(json.dumps(data, indent=2) + '\n')
    return data


def mirror_pass_medians(frames):
    by_name = {}
    for frame in frames:
        for name, value in frame['passes_ms'].items():
            by_name.setdefault(name.split(': ')[-1], []).append(value)
    return {name: statistics.median(values) for name, values in by_name.items()}


def mirror_cost():
    destination = WORKING / 'WP14'
    destination.mkdir(parents=True, exist_ok=True)
    scratch = ROOT / 'tmp/waters-wp14'
    scratch.mkdir(parents=True, exist_ok=True)
    commit = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    with tempfile.TemporaryDirectory(prefix='cost-', dir=scratch) as directory:
        store = Path(directory) / 'store'
        run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook',
             '--', 'cook', 'tests/water/assets', str(store)])
        env = dict(os.environ, THRUM_WATER_PROOF='mirror-cost', THRUM_WATER_OUTPUT=directory,
                   THRUM_ASSET_STORE=str(store), THRUM_WATER_RECIPE='portable',
                   THRUM_REQUIRE_GPU='1', THRUM_WATER_COMMIT=commit)
        run(['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
             '--test', 'it', 'proof_gpu::', '--', '--nocapture'], env=env)
        data = json.loads((Path(directory) / 'mirror-cost.json').read_text())
    assert data['target'] == 'mac-metal' and data['extent'] == [2560, 1440] and not data['capture']
    data['host'] = platform.platform()
    data['load'] = os.getloadavg()
    for view in data['views']:
        prior = view['prior']
        assert prior['optics_enabled'] and not prior['scene_mirror_enabled']
        assert all(arm['camera'] == prior['camera'] for arm in view['arms']), 'cost camera changed between treatments'
        assert all(not frame['active_levels'] for frame in prior['frames'])
        assert all(any(name.endswith(': water gather') for name in frame['passes_ms'])
                   for frame in timed_frames(prior['frames'])), 'reference must draw the screen-space gather'
        prior_passes = mirror_pass_medians(timed_frames(prior['frames']))
        prior.update({
            'commit': commit,
            'treatment': 'Pre-mirror screen-space optics reconstructed on this revision at the same camera',
            'main_opaque_median_ms': prior_passes['synthetic forward opaque'],
            'pass_medians_ms': prior_passes,
        })
        zero_passes = mirror_pass_medians(view['arms'][0]['frames'])
        view['summary'] = []
        view['investigations'] = timestamp_gaps(prior['frames'], arm='prior')
        for arm in view['arms']:
            frames = arm['frames']
            view['investigations'].extend(timestamp_gaps(frames, arm=arm['count']))
            frames = timed_frames(frames)
            expected = arm['count']
            actual = {len(frame['active_levels']) for frame in frames}
            assert all(sorted(frame['active_levels']) == sorted(view['levels'][:expected]) for frame in frames), (
                f'{view["name"]}: mismatched active water levels with count {expected}'
            )
            pass_medians = mirror_pass_medians(frames)
            by_phase = {}
            for name, advances in [('tick', True), ('repeat', False)]:
                phase = [frame for frame in frames if frame['tick_frame'] == advances]
                assert phase, f'missing {name} work'
                by_phase[name] = {'frames': len(phase),
                                  'total_median_ms': statistics.median(frame['gpu_ms'] for frame in phase)}
            summary = {
                'samples_by_phase': by_phase,
                'pass_medians_ms': pass_medians,
                'requested_count': expected, 'active_counts': sorted(actual),
                'main_opaque_median_ms': statistics.median(frame['passes_ms']['synthetic forward opaque'] for frame in frames),
                'secondary_opaque_median_ms': statistics.median(
                    sum(value for name, value in frame['passes_ms'].items() if 'secondary view opaque' in name)
                    for frame in frames),
                'filter_median_ms': statistics.median(
                    sum(value for name, value in frame['passes_ms'].items() if name.endswith('water mirror filter'))
                    for frame in frames),
                'total_median_ms': statistics.median(frame['gpu_ms'] for frame in frames),
            }
            assert all(
                sum('secondary view opaque' in name for name in frame['passes_ms'])
                == len(frame['active_levels']) for frame in frames
            ), 'secondary draw timings do not match the live requests'
            view['summary'].append(summary)
            assert actual == {expected}, f'{view["name"]}: expected {expected} live mirror views, observed {actual}'
            for name, reading in pass_medians.items():
                previous_ms = prior_passes.get(name, 0)
                if previous_ms > 0 and reading >= 1.25 * previous_ms:
                    view['investigations'].append({
                        'tripwire': 'pass cost at least 25% above the prior view',
                        'pass': name, 'arm': expected, 'previous_ms': previous_ms,
                        'current_ms': reading, 'zero_view_ms': zero_passes.get(name),
                    })
            if summary['total_median_ms'] > 1000 / 120:
                view['investigations'].append({
                    'tripwire': '120 Hz interval', 'arm': expected,
                    'main_opaque_ms': summary['main_opaque_median_ms'],
                    'secondary_opaque_ms': summary['secondary_opaque_median_ms'],
                    'mirror_filter_ms': summary['filter_median_ms'],
                    'five_largest_passes_ms': sorted(pass_medians.items(), key=lambda row: -row[1])[:5],
                })
        _, one, two = view['summary']
        for field in ('secondary_opaque_median_ms', 'filter_median_ms'):
            if two[field] > 2.0 * one[field]:
                view['investigations'].append({
                    'tripwire': 'higher than double the cost for two viewports at the same extent',
                    'measure': field, 'one_view_ms': one[field], 'two_view_ms': two[field],
                })
    path = destination / f'mirror-cost-{commit[:12]}.json'
    path.write_text(json.dumps(data, indent=2) + '\n')
    return data


PRESETS = ['low', 'medium', 'high', 'ultra']


def preset_rows(record):
    """One row per recipe and phase: the whole frame beside the water-absent run, by pass."""
    rows = {}
    for device, pair in record['recipes'].items():
        if 'phases' not in pair:
            rows[device] = {'unqualified': pair.get('unqualified')}
            continue
        rows[device] = {}
        for phase, label in (('step', 'tick frames'), ('repeat', 'repeat frames')):
            wet, absent = (pair['phases'][arm][phase] for arm in ('full', 'absent'))
            water_passes = {name: ms for name, ms in wet['passes_ms'].items()
                            if name not in absent['passes_ms']}
            span = wet['gpu_span_ms']
            rows[device][label] = {
                'gpu_span_ms': span,
                'water_absent_gpu_span_ms': absent['gpu_span_ms'],
                'gpu_pass_sum_ms': wet['gpu_ms'],
                'water_absent_gpu_pass_sum_ms': absent['gpu_ms'],
                'completion_upper_ms': wet['completion_upper_ms'],
                'water_absent_completion_upper_ms': absent['completion_upper_ms'],
                'water_passes_ms': dict(sorted(water_passes.items(), key=lambda pair: -pair[1])),
                'all_passes_ms': wet['passes_ms'],
                'beside_display_8_33_ms': None if span is None else span - 1000 / 120,
                'beside_floor_33_3_ms': None if span is None else span - 1000 / 30,
                'inside_display': None if span is None else span <= 1000 / 120,
                'inside_floor': None if span is None else span <= 1000 / 30,
            }
    return rows


def measure_showcase_quality():
    """WP36.5: the paired Showcase-extent Gale chase at each preset on both Mac recipes."""
    summary = {'presets': {}, 'targets_ms': {'display_120hz': 1000 / 120, 'floor_30fps': 1000 / 30},
               'note': ('Taken under the gpu lock while other builders work, with the machine loaded. '
                        'Review flagged rows against the paired measurement.')}
    failures = {}
    for preset in PRESETS:
        record, path, incomplete = measure_showcase_gale(preset)
        if incomplete:
            failures[preset] = incomplete
        investigations = []
        for device, pair in record['recipes'].items():
            for item in pair.get('investigations', []):
                investigations.append(dict(item, recipe=device))
            for phase in ('step', 'repeat'):
                if 'phases' not in pair:
                    continue
                wet = pair['phases']['full'][phase]
                if over := gale_over_budget(wet, 30):
                    hot = sorted(wet['passes_ms'].items(), key=lambda row: -row[1])[:5]
                    investigations.append({
                        'tripwire': 'the 33.3 ms floor', 'recipe': device, 'phase': phase, 'over': over,
                        'largest_passes_ms': dict(hot),
                        'water_absent_gpu_ms': pair['phases']['absent'][phase]['gpu_ms'],
                    })
        summary['presets'][preset] = {
            'record': str(path.relative_to(ROOT)), 'commit': record['commit'], 'take': record,
            'load_before': record['load_before'], 'load_after': record['load_after'],
            'recipes': preset_rows(record), 'investigations': investigations,
        }
    summary['commit'] = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    path = WORKING / 'WP36' / f'gale-quality-{summary["commit"][:12]}.json'
    path.write_text(json.dumps(summary, indent=2) + '\n')
    for preset, entry in summary['presets'].items():
        for device, phases in entry['recipes'].items():
            for label, row in phases.items():
                if isinstance(row, dict) and 'gpu_span_ms' in row:
                    def ms(field):
                        value = row[field]
                        return ' n/a ' if value is None else f'{value:5.2f}'
                    print(f"{preset:7} {device:10} {label:13} span {ms('gpu_span_ms')} ms "
                          f"(absent {ms('water_absent_gpu_span_ms')}) sum {ms('gpu_pass_sum_ms')} "
                          f"completion upper {ms('completion_upper_ms')} ms")
    if failures:
        raise SystemExit(f'Unqualified preset records at {path.relative_to(ROOT)}: {failures}')
    return summary


