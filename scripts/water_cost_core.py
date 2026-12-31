#!/usr/bin/env python3
"""Paired water cost record. Timing numbers are tripwires, never pass thresholds."""
import argparse
import json
import math
import os
from pathlib import Path
import platform
import re
import statistics
import subprocess
import tempfile

import water_review

ROOT = Path(__file__).resolve().parents[1]
# The first-frame and island records are test data later checks compare with; record writes a new take to the
# working folder, and promoting it is copying it over the fixture.
RECORDS = {'first-frame': ROOT / 'tests/fixtures/waters/first-frame-cost.json',
           'gale': ROOT / 'tests/water/tests/fixtures/gale-cost-prior.json',
           'island': ROOT / 'tests/fixtures/waters/island-cost.json',
           'wake': ROOT / '.evidence/WATERS/M6/cost.json',
           'foam': ROOT / '.evidence/WATERS/M7/cost.json',
           'surf': ROOT / '.evidence/WATERS/WP21/surf-cost.json',
           'channel': ROOT / '.evidence/WATERS/WP9/channel-cost.json',
           'river-calm': ROOT / '.evidence/RIVERS/WP5/river-calm-cost.json',
           'river-all': ROOT / '.evidence/RIVERS/WP7/river-all-cost.json',
           'fall': ROOT / '.evidence/RIVERS/WP6/fall-cost.json',
           'river': ROOT / '.evidence/RIVERS/WP4/river-cost.json',
           'rain-puddles': ROOT / 'tests/fixtures/puddles/yard-water-cost.json',
           'rain-rings': ROOT / 'tests/fixtures/puddles/rain-rings-cost.json',
           'rain-ground': ROOT / '.evidence/PUDDLES/WP5/rain-ground-cost.json',
           'rain-all': ROOT / '.evidence/PUDDLES/WP7/yard-cost.json',
           'rain-footfall': ROOT / '.evidence/PUDDLES/WP8/rain-footfall-cost.json',
           'rain-moving-boat': ROOT / '.evidence/PUDDLES/WP11/rain-moving-boat-cost.json',
           'rain-slanted-shelter': ROOT / '.evidence/PUDDLES/WP10/rain-slanted-shelter-cost.json',
           'under': ROOT / 'tests/fixtures/waters/dive-cost-prior.json',
           'under-light': ROOT / 'tests/fixtures/waters/under-light-wp15.json',
           'shallow-beams': ROOT / 'tests/water/tests/fixtures/shallow-beams-wp16.json',
           'optics': ROOT / 'tests/fixtures/waters/optics-cost-prior.json',
           'mirror': ROOT / 'tests/fixtures/waters/island-cost.json'}
WORKING = ROOT / '.evidence/WATERS'
# The island record taken before the records moved to fixtures names the first-frame record by its old path,
# which ends in this name.
FIRST_FRAME_FORMER = '/WATERS/M2-cost.json'
WAKE_HISTORY = ROOT / 'tests/water/tests/fixtures/wake-cost-prior.json'
SURF_HISTORY = ROOT / 'tests/water/tests/fixtures/surf-cost-prior.json'
RIVER_HISTORY = ROOT / 'tests/water/tests/fixtures/river-cost-wp4.json'
FLOW_HISTORY = ROOT / 'tests/water/tests/fixtures/river-cost-wp5.json'
WP13_SURF = ROOT / 'tests/water/tests/fixtures/surf-cost-wp13.json'
SURF_CACHE_INVESTIGATION = ROOT / 'tests/water/tests/fixtures/surf-cache-investigation.json'
WAKE_ROUTE = {'wind': 'trade', 'view': 'overhead', 'speed_mps': 6}
WAKE_ARMS = {'with-wake': (True, True), 'without-wake': (True, False),
             'water-absent': (False, False)}
GALE_ROUTE = {'wind': 'gale', 'view': 'overhead', 'speed_mps': 6, 'recipe': 'portable'}
GALE_ARMS = {'full': (True, True, True), 'no-water': (False, False, False)}


def run(command, **kwargs):
    return subprocess.run(command, cwd=ROOT, check=True, **kwargs)


def measure(scene):
    island = scene == 'island'
    channel = scene == 'channel'
    calm_river = scene == 'river-calm'
    river_all = scene == 'river-all'
    fall = scene == 'fall'
    river = scene in ('river', 'river-calm', 'river-all', 'fall')
    output = ROOT / ({
        'fall': 'tmp/rivers-wp6/cost-current',
        'river-all': 'tmp/rivers-wp7/cost-current',
        'river-calm': 'tmp/rivers-wp5/cost-current',
        'river': 'tmp/rivers-wp4/cost-current', 'channel': 'tmp/waters-wp9/cost-current', 'island': 'tmp/waters-M4/cost-current',
    }.get(scene, 'tmp/waters-M2/cost-current'))
    output.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, THRUM_WATER_PROOF='cost', THRUM_WATER_OUTPUT=str(output))
    if channel:
        env['THRUM_WATER_CHANNEL'] = 'trade'
    else:
        env.pop('THRUM_WATER_CHANNEL', None)
    if fall:
        env['THRUM_WATER_FALL'] = 'calm'
    if river and not fall:
        env['THRUM_WATER_RIVER'] = 'calm' if (calm_river or river_all) else 'trade'
    elif channel:
        env.pop('THRUM_WATER_RIVER', None)
    if island:
        env['THRUM_WATER_ISLAND'] = 'trade'
    else:
        env.pop('THRUM_WATER_ISLAND', None)
    store = output / 'store'
    run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--', 'cook', 'tests/water/assets', str(store)])
    env['THRUM_ASSET_STORE'] = str(store)
    products = None
    if river:
        with tempfile.TemporaryDirectory(prefix='solve-', dir=output) as directory:
            solved = run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'water-scene',
                          '--', '--prepare-rivers', directory], text=True, capture_output=True)
            products = river_products(solved, Path(directory))
            # Keep measured products beside the cooked store for both GPU arms.
            river_store = output / 'rivers'
            river_store.mkdir(exist_ok=True)
            for product in products:
                key = product['key']
                (Path(directory) / f'{key}.river').replace(river_store / f'{key}.river')
            env['THRUM_WATER_RIVER_STORE'] = str(river_store)
    fall_product = None
    if fall:
        prepared = run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'water-scene',
                        '--', '--prepare-fall-river', str(river_store)], text=True, capture_output=True)
        key = prepared.stdout.strip()
        fall_product = {'key': key, 'bytes': (river_store / f'{key}.river').stat().st_size}
    run(['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene', '--test', 'it', 'proof_gpu::'], env=env)
    data = json.loads((output / 'cost.json').read_text())
    data['commit'] = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    data['host'] = platform.platform()
    data['load'] = run(['uptime'], capture_output=True, text=True).stdout.strip()
    data['build'] = 'release; concurrent machine load, not qualified cadence'
    data['refresh_hz'] = 120
    data['view'] = ('40 m island overlook in trade wind at noon; same cooked ground and sky at identical world times'
                    if island else 'camera at 2 m, bearing 90 degrees, noon; camera record gives origin and lens; identical calibration float and sky in both arms at identical world times')
    if channel:
        data['view'] = 'Narrows camera under trade wind; same cooked outlet terrain, float, post and sky in both arms'
    if river:
        data['view'] = ('Spring sill and narrows in calm with flow bands, foam, shadow and caustics, paired with identical terrain, floats and sky in both arms'
                        if river_all else
                        'Spring sill and narrows in a calm, with identical terrain, floats and sky in both arms'
                        if calm_river else
                        'Both rivers from above the lake in trade wind, with identical terrain, floats and sky in both arms')
        data['river_files'] = products
    if fall:
        data['view'] = 'Fall cost overlook at 1440p, paired with identical cooked terrain and sky'
        data['fall_product'] = fall_product
    data['scene'] = scene
    data['estimates'] = {'surface_vertices': 200000, 'surface_gpu_ms': 'unmeasured in design; largest term', 'long_cache_gpu_ms': '0.2-0.3', 'previous_inverted_cache_gpu_ms': 3.6, 'broadsides_surface_ms': 10.5}
    data['summary'] = []
    for arm in data['arms']:
        for tick in [True, False]:
            frames = [f for f in arm['frames'] if f['tick_frame'] == tick]
            if not frames:
                raise ValueError('missing tick or repeat frames')
            submitted = frames
            frames = timed_frames(submitted)
            names = set().union(*(f['passes_ms'] for f in frames))
            passes = {name: statistics.median(f['passes_ms'][name] for f in frames if name in f['passes_ms']) for name in sorted(names)}
            data['summary'].append({'water': arm['water'], 'tick_frame': tick, 'samples': len(submitted), 'timestamped_samples': len(frames), 'gpu_ms': statistics.median(f['gpu_ms'] for f in frames), 'cpu_wall_ms': statistics.median(f['cpu_wall_ms'] for f in submitted), 'completion_upper_ms': statistics.median(f['completion_upper_ms'] for f in submitted), 'passes_ms': passes})
    data['investigations'] = []
    for row in data['summary']:
        if row['timestamped_samples'] < row['samples']:
            data['investigations'].append(dict(wire='missing pass timestamps', water=row['water'], tick_frame=row['tick_frame']))
        if max(row['gpu_ms'], row['completion_upper_ms']) > 1000 / data['refresh_hz']:
            largest = max(row['passes_ms'], key=row['passes_ms'].get)
            paired = next(r for r in data['summary'] if r['water'] != row['water'] and r['tick_frame'] == row['tick_frame'])
            water_ms = sum(v for k, v in row['passes_ms'].items() if k.startswith('effect '))
            data['investigations'].append(dict(
                wire='whole frame exceeds refresh interval', water=row['water'], tick_frame=row['tick_frame'],
                measurement=dict(gpu_ms=row['gpu_ms'], paired_ms=paired['gpu_ms'], effect_ms=water_ms,
                                 largest_pass=largest, completion_upper_ms=row['completion_upper_ms'])))
    if island:
        first = water_review.prior(RECORDS['first-frame'])
        previous = {row['tick_frame']: {
            label.rsplit(': ', 1)[-1]: timing for label, timing in row['passes_ms'].items()
        } for row in first['summary'] if row['water']}
        data['first_frame_record'] = str(RECORDS['first-frame'].relative_to(ROOT))
        sea_arm = next(arm for arm in data['arms'] if arm['water'])
        data['body_pixels'] = dict(zip((name for name, _ in data['body_vertices']), sea_arm['body_pixels']))
        for row in (row for row in data['summary'] if row['water']):
            old = previous[row['tick_frame']]
            for key, new_time in row['passes_ms'].items():
                old_time = old.get(key.rsplit(': ', 1)[-1])
                if old_time and key.startswith('effect ') and new_time >= old_time * 1.25:
                    data['investigations'].append({
                        'wire': 'pass grew by at least 25% compared to first-frame',
                        'water': True, 'tick_frame': row['tick_frame'],
                        'measurement': f'{key}: {old_time:.3f} -> {new_time:.3f} ms; vertices {first["vertices"]} -> {data["vertices"]}; visible coverage {sea_arm["water_pixels_shaded"]} at the island overlook.',
                        'pass': key,
                    })
    if channel:
        prior = water_review.prior(RECORDS['island'])
        data['island_record'] = {
            'path': str(RECORDS['island'].relative_to(ROOT)),
            'commit': prior['commit'], 'view': prior['view'], 'summary': prior['summary'],
        }
        data['investigations'].extend(channel_investigations(data['summary'], prior['summary']))
    if scene == 'river':
        # Keep the current channel comparison in memory and preserve its saved record.
        channel_record = measure('channel')
        data['channel_record'] = {key: channel_record[key] for key in ('view', 'commit', 'summary')}
        for row, label, baseline, duration in channel_growth(data['summary'], channel_record['summary']):
            opposite = next(arm for arm in data['summary']
                            if arm['water'] != row['water'] and arm['tick_frame'] == row['tick_frame'])
            data['investigations'].append({
                'wire': 'pass grew by at least 25% compared to channel',
                'water': row['water'], 'tick_frame': row['tick_frame'], 'pass': label,
                'measurement': f'{label} grew from {baseline:.3f} ms to {duration:.3f} ms.',
                'paired_ms': opposite['passes_ms'].get(label),
            })
    if calm_river:
        prior = water_review.prior(RIVER_HISTORY)
        data['wp4'] = prior
        for row, label, baseline, duration in channel_growth(data['summary'], prior['summary']):
            data['investigations'].append({
                'wire': 'pass grew by at least 25% compared to WP4',
                'water': row['water'], 'tick_frame': row['tick_frame'], 'pass': label,
                'measurement': f'{label} grew from {baseline:.3f} ms to {duration:.3f} ms.',
            })
        for row in data['summary']:
            if row['water']:
                new_passes = {label: ms for label, ms in row['passes_ms'].items()
                              if 'river flow bands' in label or 'whitewater' in label}
                data['investigations'].append({
                    'wire': 'added river passes', 'water': True, 'tick_frame': row['tick_frame'],
                    'measurement': new_passes,
                })
    if river_all:
        prior = water_review.prior(FLOW_HISTORY)
        data['wp5'] = {key: prior[key] for key in ('extent', 'view', 'commit', 'summary')}
        for row, label, baseline, duration in channel_growth(data['summary'], prior['summary']):
            data['investigations'].append({
                'wire': 'pass grew by at least 25% compared to WP5',
                'water': row['water'], 'tick_frame': row['tick_frame'], 'pass': label,
                'measurement': f'{label} grew from {baseline:.3f} ms to {duration:.3f} ms.',
            })
        for row in data['summary']:
            if row['water']:
                new_passes = {label: ms for label, ms in row['passes_ms'].items()
                              if 'caustic' in label or 'river flow bands' in label or 'whitewater' in label}
                data['investigations'].append({
                    'wire': 'added river passes', 'water': True, 'tick_frame': row['tick_frame'],
                    'measurement': new_passes,
                })
    if fall:
        prior = water_review.prior(FLOW_HISTORY)
        data['wp5'] = {key: prior[key] for key in ('extent', 'view', 'commit', 'summary')}
        for row, label, baseline, duration in channel_growth(data['summary'], prior['summary']):
            data['investigations'].append({
                'wire': 'pass grew by at least 25% compared to WP5',
                'water': row['water'], 'tick_frame': row['tick_frame'], 'pass': label,
                'measurement': f'{label} grew from {baseline:.3f} ms to {duration:.3f} ms.',
            })
    return data


def river_products(solved, directory):
    by_name = {}
    for name, gauge, seconds, steps, rate, imbalance in re.findall(
        r'river sample (.+?) gauge=([\d.]+) seconds=([\d.]+) steps=(\d+) '
        r'level_rate=([\d.e+-]+) imbalance=([\d.e+-]+)', solved.stderr
    ):
        by_name.setdefault(name, []).append({
            'gauge': float(gauge), 'seconds': float(seconds), 'steps': int(steps),
            'level_rate': float(rate), 'imbalance': float(imbalance),
        })
    return [
        {'name': name, 'key': key, 'bytes': (directory / f'{key}.river').stat().st_size,
         'samples': by_name[name]}
        for name, key in zip(('Spring stream', 'Lake river'), solved.stdout.splitlines(), strict=True)
    ]


def comparable_pass(label):
    # Contribution indices depend on what the scene declares. Fixed scene
    # passes retain their complete name.
    return label.rsplit(': ', 1)[-1] if label.startswith('effect ') else label


def channel_growth(summary, island):
    prior = {(row['water'], row['tick_frame']): row['passes_ms'] for row in island}
    for row in summary:
        old = {comparable_pass(label): duration
               for label, duration in prior[row['water'], row['tick_frame']].items()}
        for label, duration in row['passes_ms'].items():
            baseline = old.get(comparable_pass(label))
            if baseline and duration >= baseline * 1.25:
                yield row, label, baseline, duration


def channel_investigations(summary, island):
    arms = {(row['water'], row['tick_frame']): row for row in summary}
    for row, label, baseline, duration in channel_growth(summary, island):
        paired = arms[not row['water'], row['tick_frame']]
        other = paired['passes_ms'].get(label)
        control = f' Paired arm {other:.3f} ms.' if other is not None else ' Absent in the paired arm.'
        yield {
            'wire': 'pass grew by at least 25% compared to island',
            'water': row['water'], 'tick_frame': row['tick_frame'], 'pass': label,
            'island_ms': baseline, 'channel_ms': duration, 'paired_ms': other,
            'measurement': (f'{label}: {baseline:.3f} -> {duration:.3f} ms.' + control
                            + f" Channel frame pass sum {row['gpu_ms']:.3f} ms, "
                            + f"completion upper bracket {row['completion_upper_ms']:.3f} ms."),
        }


def validate(data, scene):
    assert data['target'] == 'mac-metal' and data['extent'] == [2560, 1440]
    assert data['capture'] is False and data['vertices'] > 0
    assert data['resources'] and data['load'] and data['commit']
    assert {arm['water'] for arm in data['arms']} == {True, False}
    for arm in data['arms']:
        assert arm['calibration_float'] == (scene == 'first-frame')
        assert arm['frames'] and arm['storage']
        assert {f['tick_frame'] for f in arm['frames']} == {True, False}
        if arm['water']:
            assert arm['water_pixels_shaded'] > 0
            assert all(any('water surface' in p for p in f['passes_ms']) for f in timed_frames(arm['frames']))
        else:
            assert all(not any('water surface' in p for p in f['passes_ms']) for f in arm['frames'])
    for row in data['summary']:
        assert row['gpu_ms'] > 0 and row['passes_ms'] and row['samples'] > 0
        if max(row['gpu_ms'], row['completion_upper_ms']) > 1000 / data['refresh_hz']:
            assert any(i['water'] == row['water'] and i['tick_frame'] == row['tick_frame'] and i['measurement'] for i in data['investigations'])
    if scene == 'channel':
        assert data['island_record']['summary']
        investigated = {(item['water'], item['tick_frame'], item['pass'])
                        for item in data['investigations']
                        if item['wire'] == 'pass grew by at least 25% compared to island'
                        and item.get('measurement')}
        for row, label, _, _ in channel_growth(data['summary'], data['island_record']['summary']):
            assert (row['water'], row['tick_frame'], label) in investigated, label
        assert dict(data['body_vertices'])['Lake outlet'] > 0
    if scene == 'river':
        assert [len(file['samples']) for file in data['river_files']] == [3, 5]
        assert all(file['bytes'] > 0 and all(sample['steps'] > 0 for sample in file['samples'])
                   for file in data['river_files'])
        investigated = {(item['water'], item['tick_frame'], item['pass'])
                        for item in data['investigations']
                        if item['wire'] == 'pass grew by at least 25% compared to channel'
                        and item.get('measurement')}
        for row, label, _, _ in channel_growth(data['summary'], data['channel_record']['summary']):
            assert (row['water'], row['tick_frame'], label) in investigated, label
        for name in ['Spring stream', 'Lake river']:
            assert any(n.startswith(name) and count > 0 for n, count in data['body_vertices'])
    if scene == 'river-calm':
        assert data['extent'] == [2560, 1440] == data['wp4']['extent']
        wet = [row for row in data['summary'] if row['water']]
        assert all(any('river flow bands' in label for label in row['passes_ms']) for row in wet)
        assert any('whitewater' in label for row in wet for label in row['passes_ms'])
        investigated = {(item['water'], item['tick_frame'], item['pass'])
                        for item in data['investigations']
                        if item['wire'] == 'pass grew by at least 25% compared to WP4'}
        for row, label, _, _ in channel_growth(data['summary'], data['wp4']['summary']):
            assert (row['water'], row['tick_frame'], label) in investigated, label
    if scene == 'river-all':
        assert data['extent'] == [2560, 1440] == data['wp5']['extent']
        wet = [row for row in data['summary'] if row['water']]
        assert all(any('river flow bands' in label for label in row['passes_ms']) for row in wet)
        assert any('whitewater' in label for row in wet for label in row['passes_ms'])
        assert any('caustic' in label for row in wet for label in row['passes_ms'])
        investigated = {(item['water'], item['tick_frame'], item['pass'])
                        for item in data['investigations']
                        if item['wire'] == 'pass grew by at least 25% compared to WP5'}
        for row, label, _, _ in channel_growth(data['summary'], data['wp5']['summary']):
            assert (row['water'], row['tick_frame'], label) in investigated, label
    if scene == 'fall':
        assert data['wp5']['extent'] == [2560, 1440]
        wet = [row for row in data['summary'] if row['water']]
        assert all(any('waterfall sheet' in label for label in row['passes_ms']) for row in wet)
        assert any('interaction waves' in label for row in wet for label in row['passes_ms'])
        assert any('whitewater' in label for row in wet for label in row['passes_ms'])
        investigated = {(item['water'], item['tick_frame'], item['pass'])
                        for item in data['investigations']
                        if item['wire'] == 'pass grew by at least 25% compared to WP5'}
        for row, label, _, _ in channel_growth(data['summary'], data['wp5']['summary']):
            assert (row['water'], row['tick_frame'], label) in investigated, label
    if scene == 'island':
        named = data['first_frame_record']
        assert named == str(RECORDS['first-frame'].relative_to(ROOT)) or named.endswith(FIRST_FRAME_FORMER)
        assert set(data['body_pixels']) == {'Sea', 'Lake', 'Pond'}
        assert all(count > 0 for count in data['body_pixels'].values())
        assert len(data['body_vertices']) == 3 and sum(n for _, n in data['body_vertices']) == data['vertices']
        assert all(n > 0 for _, n in data['body_vertices'])


def timestamp_gaps(frames, **dimensions):
    count = len(timed_frames(frames))
    if count == len(frames):
        return []
    return [dict(wire='missing pass timestamps', timestamped_samples=count,
                 submitted_samples=len(frames), **dimensions)]


def timed_frames(frames):
    timed = [f for f in frames if f.get('gpu_ms') is not None and f.get('passes_ms')
             and not f.get('timing_fault')]
    if any(not math.isfinite(f['gpu_ms']) or f['gpu_ms'] <= 0 for f in timed):
        raise ValueError('invalid GPU timing')
    if not timed:
        raise ValueError('missing GPU timing for entire group')
    return timed


def wake_summary(frames):
    summary = {}
    for name, step in [('step', True), ('repeat', False)]:
        group = [frame for frame in frames if frame['tick_frame'] == step]
        timed = timed_frames(group)
        assert group and all(frame['completion_upper_ms'] > 0 for frame in group)
        assert all(frame['gpu_ms'] > 0 and frame['passes_ms'] for frame in timed)
        passes = {}
        for frame in timed:
            for label, elapsed in frame['passes_ms'].items():
                passes.setdefault(label.rsplit(': ', 1)[-1], []).append(elapsed)
        spans = [frame['whole_timed_gpu_ms'] for frame in timed
                 if frame.get('whole_timed_gpu_ms') is not None]
        if any(not math.isfinite(ms) or ms <= 0 for ms in spans):
            raise ValueError(f'{name}: invalid GPU span')
        summary[name] = {
            'samples': len(group), 'timestamped_samples': len(timed),
            'span_samples': len(spans),
            'gpu_span_ms': statistics.median(spans) if spans else None,
            'gpu_ms': statistics.median(frame['gpu_ms'] for frame in timed) if timed else None,
            'completion_upper_ms': statistics.median(frame['completion_upper_ms'] for frame in group),
            'passes_ms': {key: statistics.median(values) for key, values in sorted(passes.items())},
        }
    return summary


def gale_view(record, commit):
    assert record['target'] == 'mac-metal' and record['extent'] == [2560, 1440]
    assert record['capture'] is False and record['commit'] == commit
    assert record['recipe'] == GALE_ROUTE['recipe']
    reference = [(f['tick'], f['alpha']) for f in record['arms'][0]['frames']]
    results = {}
    for (name, expected), arm in zip(GALE_ARMS.items(), record['arms'], strict=True):
        assert (arm['water'], arm['wake'], arm['foam']) == expected
        assert [(f['tick'], f['alpha']) for f in arm['frames']] == reference
        assert bool(arm['water_pixels_shaded']) == expected[0]
        assert all(('interaction' in frame) == expected[1] for frame in arm['frames'])
        assert all(('foam' in frame) == expected[2] for frame in arm['frames'])
        if expected[2]:
            assert all(frame['foam']['pattern'] is not None for frame in arm['frames'])
        summary = wake_summary(arm['frames'])
        measured = set().union(*(phase['passes_ms'] for phase in summary.values()))
        if measured:
            assert ('water surface' in measured) == expected[0]
            assert ('water gather' in measured) == expected[0]
            assert ('interaction waves' in measured) == expected[1]
            assert ('whitewater' in measured) == expected[2]
        results[name] = summary
    return results


def gale_investigations(current, prior):
    investigations = []
    for arm, phases in current.items():
        for phase, row in phases.items():
            peers = {name: take[phase] for name, take in current.items() if name != arm}
            old = prior[arm][phase]
            passes = row['passes_ms']
            measurements = {'arm': arm, 'phase': phase, 'previous_gpu_ms': old['gpu_ms'],
                            'gpu_ms': row['gpu_ms'], 'completion_upper_ms': row['completion_upper_ms'],
                            'paired_completion_upper_ms': {
                                name: other['completion_upper_ms'] for name, other in peers.items()}}
            if row['timestamped_samples'] != row['samples']:
                investigations.append(dict(measurements, wire='missing pass timestamps',
                    timestamped_samples=row['timestamped_samples'], submitted_samples=row['samples']))
            if max(row['gpu_ms'] or 0, row['completion_upper_ms']) > 1000 / 120:
                largest = sorted(passes.items(), key=lambda entry: entry[1], reverse=True)[:3]
                investigations.append(dict(measurements, wire='frame or completion bracket exceeds one refresh',
                    largest_passes_ms=dict(largest)))
            for term, after in {'gpu_ms': row['gpu_ms'], 'completion_upper_ms': row['completion_upper_ms'],
                                **passes}.items():
                before = old.get(term, old['passes_ms'].get(term))
                if before and after is not None and after >= 1.25 * before:
                    paired = {name: other.get(term, other['passes_ms'].get(term))
                              for name, other in peers.items()}
                    investigations.append(dict(measurements, wire='same-view cost grew by at least 25%',
                        term=term, before_ms=before, after_ms=after, paired_ms=paired))
    return investigations


def measure_gale(action):
    commit = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    prior = water_review.prior(RECORDS['gale']) if action == 'check' else None
    record = dict(commit=commit, target='mac-metal', extent=[2560, 1440], capture=False,
                  route=GALE_ROUTE, host=platform.platform(), views={},
                  load=run(['uptime'], capture_output=True, text=True).stdout.strip())
    if prior is not None:
        for key in ('target', 'extent', 'capture', 'route'):
            assert prior[key] == record[key], key
        assert set(prior['views']) == {'sea', 'lake'}
        record['prior'] = {key: prior[key] for key in ('commit', 'host', 'load')}
    scratch = ROOT / 'tmp/waters-wp10'
    scratch.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='gale-cost-', dir=scratch) as staging:
        store = Path(staging) / 'store'
        run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--',
             'cook', 'tests/water/assets', str(store)])
        env = {key: value for key, value in os.environ.items() if not key.startswith('THRUM_WATER_')}
        env.update(THRUM_WATER_PROOF='gale-cost', THRUM_WATER_COMMIT=commit,
                   THRUM_WATER_OUTPUT=staging, THRUM_ASSET_STORE=str(store), THRUM_REQUIRE_GPU='1',
                   THRUM_WATER_RECIPE=GALE_ROUTE['recipe'], THRUM_WATER_FOAM=GALE_ROUTE['wind'],
                   THRUM_WATER_VIEW=GALE_ROUTE['view'], THRUM_WATER_SPEED=str(GALE_ROUTE['speed_mps']))
        for location in ('sea', 'lake'):
            run(['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
                 '--test', 'it', 'proof_gpu::'], env=dict(env, THRUM_WATER_LOCATION=location))
            submitted = json.loads((Path(staging) / 'gale-cost.json').read_text())
            summary = gale_view(submitted, commit)
            view = dict(summary=summary)
            if prior is not None:
                previous = prior['views'][location]['summary']
                view.update(previous=previous, current_frames=submitted['arms'],
                            investigations=gale_investigations(summary, previous))
            record['views'][location] = view
    destination = WORKING / 'WP10'
    destination.mkdir(parents=True, exist_ok=True)
    name = 'gale-cost-prior' if prior is None else 'gale-cost'
    path = destination / f'{name}-{commit[:12]}.json'
    path.write_text(json.dumps(record, indent=2) + '\n')
    return record


def showcase_gale_extent():
    routes = ROOT / 'tests/v1-game/routes'
    extents = {tuple(json.loads((routes / route).read_text())['render_extent'])
               for route in ['exit-flythrough.json', 'exit-held.json', 'exit-fast-yaw.json']}
    assert len(extents) == 1, 'Showcase Mac routes do not share an extent'
    return list(extents.pop())


def gale_over_budget(row, hz):
    # A pass sum may include overlapping work. A span can include gaps.
    # Completion also includes untimed commands, the queue and host work.
    readings = {'pass_sum_ms': row['gpu_ms'], 'gpu_span_ms': row['gpu_span_ms'],
                'completion_upper_ms': row['completion_upper_ms']}
    return {key: ms for key, ms in readings.items() if ms is not None and ms > 1000 / hz}


def showcase_gale_pair(take, extent, resolved):
    assert take['target'] == 'mac-metal' and take['capture'] is False
    assert take['extent'] == extent
    assert (take['resolved_recipe'], take['reconstruction']) == resolved
    assert take['water_kernels'] == 'portable-wgsl'
    assert take['shadow_calibration']
    full, dry = take['arms']
    def chronology(arm):
        return [(row['tick'], row['alpha'], row['tick_frame']) for row in arm['frames']]
    assert chronology(full) == chronology(dry)
    assert (full['water'], full['wake'], full['foam']) == (True, True, True)
    assert (dry['water'], dry['wake'], dry['foam']) == (False, False, False)
    assert full['water_resources'] and not dry['water_resources']
    assert all(row['foam']['pattern'] is not None and bool(row['interaction']['endpoints'])
               for row in full['frames'])
    arms = {name: wake_summary(arm['frames']) for name, arm in (('full', full), ('absent', dry))}
    for phase in ('step', 'repeat'):
        wet, absent = (arms[name][phase] for name in ('full', 'absent'))
        for row in (wet, absent):
            assert 0 < row['timestamped_samples'] <= row['samples'], (resolved, phase, row)
        assert 'water surface' in wet['passes_ms'] and 'water surface' not in absent['passes_ms']
    for name, arm in (('full', full), ('absent', dry)):
        for phase, is_tick in (('step', True), ('repeat', False)):
            segments = [row['native_segment']['ms'] for row in arm['frames']
                        if row['tick_frame'] == is_tick and row.get('native_segment', {}).get('ms') is not None]
            arms[name][phase]['native_segment_ms'] = statistics.median(segments) if segments else None
    investigations = []
    for phase in ('step', 'repeat'):
        wet, absent = (arms[name][phase] for name in ('full', 'absent'))
        for label, row in (('full', wet), ('absent', absent)):
            if row['timestamped_samples'] < row['samples']:
                investigations.append(dict(tripwire='missing pass timestamps', phase=phase, arm=label))
            if row['span_samples'] < row['timestamped_samples']:
                investigations.append(dict(tripwire='missing GPU span', phase=phase, arm=label))
            if over := gale_over_budget(row, 120):
                hot = sorted(row['passes_ms'].items(), key=lambda pair: pair[1], reverse=True)[:5]
                investigations.append({
                    'tripwire': 'one 120 Hz interval', 'phase': phase, 'arm': label, 'over': over,
                    'largest_passes_ms': dict(hot),
                    'wet_minus_absent_gpu_ms': wet['gpu_ms'] - absent['gpu_ms'],
                    'absent_is_over_on_gpu': absent['gpu_ms'] > 1000 / 120,
                })
    return {'phases': arms, 'investigations': investigations, 'submitted': take}


def measure_showcase_gale(quality=None):
    extent = showcase_gale_extent()
    commit = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()

    def load():
        return run(['uptime'], capture_output=True, text=True).stdout.strip()

    view = 'chase' if quality else 'overhead'
    record = dict(commit=commit, extent=extent, target='mac-metal', capture=False,
                  host=platform.platform(), load_before=load(), recipes={},
                  route={'wind': 'gale', 'view': view, 'speed_mps': 12})
    if quality:
        record['quality'] = quality
    scratch = ROOT / 'tmp/waters-wp11'
    scratch.mkdir(parents=True, exist_ok=True)
    env = {key: value for key, value in os.environ.items() if not key.startswith('THRUM_WATER_')}
    env.update(THRUM_WATER_PROOF='gale-recipe-cost', THRUM_WATER_COMMIT=commit,
               THRUM_REQUIRE_GPU='1', THRUM_WATER_PRESENTATION='recipe', THRUM_WATER_FOAM='gale',
               THRUM_WATER_VIEW=view, THRUM_WATER_SPEED='12', THRUM_WATER_LOCATION='sea')
    if quality:
        env['THRUM_WATER_QUALITY'] = quality
    destination = WORKING / ('WP36' if quality else 'WP11')
    destination.mkdir(parents=True, exist_ok=True)
    incomplete = {}
    with tempfile.TemporaryDirectory(prefix='gale-showcase-', dir=scratch) as out:
        staging = Path(out)
        store = staging / 'store'
        run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--',
             'cook', 'tests/water/assets', str(store)])
        for device, alias, resolved in [('apple-tile', 'native', ('AppleTile', 'MetalFx')),
                                        ('portable', 'portable', ('Portable', 'Taau'))]:
            before = load()
            run(['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
                 '--test', 'it', 'proof_gpu::'], env=dict(env, THRUM_RECIPE=device,
                 THRUM_WATER_RECIPE=alias, THRUM_ASSET_STORE=store, THRUM_WATER_OUTPUT=staging))
            take = json.loads((staging / 'gale-recipe-cost.json').read_text())
            assert take['commit'] == commit
            suffix = f'-{quality}' if quality else ''
            raw = destination / f'gale-showcase-{commit[:12]}{suffix}-{device}.json'
            raw.write_text(json.dumps(take, indent=2) + '\n')
            try:
                pair = showcase_gale_pair(take, extent, resolved)
            except AssertionError as error:
                # A refusal is retained on its own target and does not erase the other recipe.
                incomplete[device] = str(error) or 'scene or timing receipt did not validate'
                pair = {'submitted': take, 'unqualified': incomplete[device]}
            if quality and 'unqualified' not in pair:
                resolved_quality = take['arms'][0].get('water_quality') or {}
                if resolved_quality.get('asked') != quality:
                    incomplete[device] = f'water prepared {resolved_quality} for {quality}'
            record['recipes'][device] = dict(pair, load_before=before, load_after=load())
    record['load_after'] = load()
    suffix = f'-{quality}' if quality else ''
    path = destination / f'gale-showcase-{commit[:12]}{suffix}.json'
    if quality:
        path.write_text(json.dumps(record, indent=2) + '\n')
        return record, path, incomplete
    path.write_text(json.dumps(record, indent=2) + '\n')
    if incomplete:
        raise SystemExit(f'Unqualified paired recipe record at {path.relative_to(ROOT)}: {incomplete}')
    return record


