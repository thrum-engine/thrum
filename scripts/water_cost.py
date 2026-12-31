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
from water_cost_core import *  # noqa: F403 -- core water cost measurements and paths
from water_cost_rain import *  # noqa: F403 -- rain, mirror and boat cost helpers

def wake_view(record, prior):
    summaries = {}
    reference = [(f['tick'], f['alpha'], f['tick_frame']) for f in record['arms'][0]['frames']]
    for (name, (water, wake)), arm in zip(WAKE_ARMS.items(), record['arms'], strict=True):
        assert (arm['water'], arm['wake']) == (water, wake)
        assert bool(arm['water_vertices']) == water and bool(arm['water_resources']) == water
        assert bool(arm['water_pixels_shaded']) == water
        assert [(f['tick'], f['alpha'], f['tick_frame']) for f in arm['frames']] == reference
        for frame in arm['frames']:
            assert ('interaction' in frame) == wake
            if wake:
                interaction = frame['interaction']
                assert interaction['endpoints'] and interaction['labelling_cpu_ms'] >= 0
                assert all(0 <= n <= 16 for n in interaction['solves']) and sum(interaction['solves']) > 0
                assert all(n > 0 for n in interaction['regions'])
            if frame['gpu_ms'] is not None:
                names = [name.rsplit(': ', 1)[-1] for name in frame['passes_ms']]
                assert ('water surface' in names) == water
                assert ('sea long waves' in names) == water
                assert ('interaction waves' in names) == (wake and frame['tick_frame'])
        summaries[name] = wake_summary(arm['frames'])

    comparisons = {}
    investigations = []
    for name, summary in summaries.items():
        if name not in prior:
            comparisons[name] = {'availability': 'No prior water-absent arm for this view. The former baseline still drew ambient water.'}
        else:
            comparisons[name] = {}
        for phase, row in summary.items():
            paired = {arm: summaries[arm][phase] for arm in WAKE_ARMS if arm != name}
            passes = row['passes_ms']
            largest = sorted(passes.items(), key=lambda item: item[1], reverse=True)[:3]
            current = {'arm': name, 'phase': phase, 'current_ms': {
                'gpu': row['gpu_ms'], 'completion_upper': row['completion_upper_ms']}}
            if row['timestamped_samples'] != row['samples']:
                investigations.append(dict(current, wire='missing pass timestamps',
                    measurement={'timestamped_samples': row['timestamped_samples'], 'submitted_samples': row['samples'],
                                 'paired_completion_upper_ms': {arm: pair['completion_upper_ms'] for arm, pair in paired.items()}}))
            if max(row['gpu_ms'] or 0, row['completion_upper_ms']) > 1000 / 120:
                investigations.append(dict(current, wire='whole frame exceeds refresh interval',
                    measurement={'largest_timed_passes_ms': dict(largest),
                                 'wake_pass_ms': passes.get('interaction waves'),
                                 'paired_gpu_ms': {arm: pair['gpu_ms'] for arm, pair in paired.items()},
                                 'paired_completion_upper_ms': {arm: pair['completion_upper_ms'] for arm, pair in paired.items()}}))
            if name not in prior:
                continue
            old = prior[name][phase]
            common = passes.keys() & old['passes_ms'].keys()
            comparisons[name][phase] = {
                'previous': old,
                'completion_upper_delta_ms': row['completion_upper_ms'] - old['completion_upper_ms'],
                'gpu_delta_ms': row['gpu_ms'] - old['gpu_ms'] if row['gpu_ms'] is not None and old['gpu_ms'] is not None else None,
                'common_pass_deltas_ms': {key: passes[key] - old['passes_ms'][key] for key in sorted(common)},
            }
            for key in sorted(common):
                before, after = old['passes_ms'][key], passes[key]
                if before > 0 and after >= before * 1.25:
                    investigations.append(dict(current, wire='pass grew by at least 25% from same-view record',
                        measurement={'pass': key, 'prior_ms': before, 'current_ms': after,
                                     'paired_pass_ms': {arm: pair['passes_ms'].get(key) for arm, pair in paired.items()}}))
    return {'arms': record['arms'], 'resources': record['resources'], 'summary': summaries,
            'historical_comparison': comparisons, 'tripwire_investigations': investigations}


def measure_wake():
    """Repeat the previous wake views and also measure each scene without water."""
    output = ROOT / 'tmp/waters-M6/cost'
    output.mkdir(parents=True, exist_ok=True)
    store = output / 'store'
    run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--',
         'cook', 'tests/water/assets', str(store)])
    env = dict(os.environ, THRUM_WATER_PROOF='cost', THRUM_ASSET_STORE=str(store),
               THRUM_WATER_WAKE=WAKE_ROUTE['wind'], THRUM_WATER_VIEW=WAKE_ROUTE['view'],
               THRUM_WATER_SPEED=str(WAKE_ROUTE['speed_mps']))
    env['THRUM_WATER_COMMIT'] = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    env.pop('THRUM_WATER_ISLAND', None)
    env.pop('THRUM_WATER_STONE', None)
    prior = water_review.prior(WAKE_HISTORY)
    assert prior['route'] == WAKE_ROUTE and prior['target'] == 'mac-metal'
    assert prior['extent'] == [2560, 1440] and prior['capture'] is False
    result = {'target': 'mac-metal', 'extent': [2560, 1440], 'capture': False, 'route': WAKE_ROUTE,
              'commit': env['THRUM_WATER_COMMIT'],
              'host': platform.platform(), 'load': run(['uptime'], capture_output=True, text=True).stdout.strip(),
              'history': {'record': str(WAKE_HISTORY.relative_to(ROOT)), 'commit': prior['commit'],
                          'host': prior['host'], 'load': prior['load']}, 'views': {}}
    for location in ('sea', 'lake'):
        view = output / location
        env.update(THRUM_WATER_OUTPUT=str(view), THRUM_WATER_LOCATION=location)
        run(['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
             '--test', 'it', 'proof_gpu::'], env=env)
        record = json.loads((view / 'cost.json').read_text())
        assert record['target'] == 'mac-metal' and record['extent'] == [2560, 1440]
        assert record['capture'] is False and record['commit'] == result['commit']
        result['views'][location] = wake_view(record, prior['views'][location])
    path = RECORDS['wake']
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(result, indent=2) + '\n')
    return result


def measure_foam():
    """Run same-view controls and keep timestamp faults and comparison context."""
    output = ROOT / 'tmp/waters-M7/cost'
    output.mkdir(parents=True, exist_ok=True)
    store = output / 'store'
    run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--',
         'cook', 'tests/water/assets', str(store)])
    env = dict(os.environ, THRUM_WATER_PROOF='cost', THRUM_ASSET_STORE=str(store),
               THRUM_WATER_FOAM='gale', THRUM_WATER_VIEW='overhead', THRUM_WATER_SPEED='6')
    for key in ('THRUM_WATER_ISLAND', 'THRUM_WATER_STONE', 'THRUM_WATER_WAKE', 'THRUM_WATER_BODIES'):
        env.pop(key, None)
    env['THRUM_WATER_COMMIT'] = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    prior_sea = water_review.prior(WAKE_HISTORY)
    prior_island = water_review.prior(RECORDS['island'])
    result = {'target': 'mac-metal', 'extent': [2560, 1440], 'capture': False,
              'commit': env['THRUM_WATER_COMMIT'], 'host': platform.platform(),
              'load': run(['uptime'], capture_output=True, text=True).stdout.strip(),
              'comparison': 'Each record includes the gale scene at the same camera and ticks with foam off. Earlier modules measured the overhead sea in trade wind and the island from the hill. Those historical records are kept with their differing forcing or camera.',
              'prior': {
                  'sea': {'path': str(WAKE_HISTORY.relative_to(ROOT)), 'route': prior_sea['route'],
                          'commit': prior_sea['commit'], 'summary': prior_sea['views']['sea']},
                  'island': {'path': str(RECORDS['island'].relative_to(ROOT)), 'route': prior_island['view'],
                             'commit': prior_island['commit'], 'summary': prior_island['summary']},
              }, 'views': {}}
    for location in ('sea', 'beach'):
        view = output / location
        env.update(THRUM_WATER_OUTPUT=str(view), THRUM_WATER_LOCATION=location)
        run(['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
             '--test', 'it', 'proof_gpu::'], env=env)
        record = json.loads((view / 'cost.json').read_text())
        assert record['target'] == 'mac-metal' and record['extent'] == [2560, 1440]
        assert record['capture'] is False and record['commit'] == result['commit']
        names = ('foam', 'foam-absent', 'water-absent')
        arms = dict(zip(names, record['arms'], strict=True))
        counters = [[(f['tick'], f['alpha']) for f in arm['frames']] for arm in arms.values()]
        assert counters[0] == counters[1] == counters[2]
        summary = {}
        for (name, arm), (water, foam) in zip(arms.items(), ((True, True), (True, False), (False, False)), strict=True):
            assert (arm['water'], arm['foam']) == (water, foam)
            assert all(('foam' in frame) == foam for frame in arm['frames'])
            if foam:
                assert all(frame['foam']['pattern'] is not None for frame in arm['frames'])
                assert any(frame['foam']['endpoints'][0] < frame['foam']['endpoints'][1] for frame in arm['frames'])
            summary[name] = wake_summary(arm['frames'])
            for frame in arm['frames']:
                if frame['gpu_ms'] is not None:
                    assert any(label.endswith('shore film') for label in frame['passes_ms']) == (foam and location == 'beach')
                    assert any(label.endswith('whitewater') for label in frame['passes_ms']) == (foam and frame['tick_frame'])
        investigations = []
        for phase in ('step', 'repeat'):
            active = summary['foam'][phase]
            control = summary['foam-absent'][phase]
            empty = summary['water-absent'][phase]
            if active['completion_upper_ms'] > 1000 / 120 or (active['gpu_ms'] or 0) > 1000 / 120:
                investigations.append({
                    'wire': '120 Hz interval', 'phase': phase,
                    'completion_ms': {name: rows[phase]['completion_upper_ms'] for name, rows in summary.items()},
                    'water_passes_ms': {label: active['passes_ms'].get(label) for label in ('whitewater', 'shore film', 'water surface')},
                })
            if not all(row['timestamped_samples'] == row['samples'] for row in (active, control, empty)):
                investigations.append({
                    'wire': 'timestamp availability', 'phase': phase,
                    'timed': {name: rows[phase]['timestamped_samples'] for name, rows in summary.items()},
                    'faults': {name: sorted(set(str(frame.get('timing_fault')) for frame in arm['frames'] if frame['gpu_ms'] is None))
                               for name, arm in arms.items()},
                })
            for name, elapsed in active['passes_ms'].items():
                base = control['passes_ms'].get(name, 0)
                if base > 0 and elapsed >= 1.25 * base:
                    investigations.append({'wire': '25 percent paired pass increase', 'phase': phase,
                                           'pass': name, 'foam_ms': elapsed, 'foam_off_ms': base,
                                       })
        result['views'][location] = {'summary': summary, 'investigations': investigations, 'record': record}
    path = RECORDS['foam']
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(result, indent=2) + '\n')
    return result


def measure_surf_arm(mode, arm=None):
    scratch = ROOT / ('tmp/waters-WP21' if arm else 'tmp/waters-WP19')
    scratch.mkdir(parents=True, exist_ok=True)
    revision = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    load_before = run(['uptime'], capture_output=True, text=True).stdout.strip()
    with tempfile.TemporaryDirectory(dir=scratch, prefix=mode + '-') as directory:
        output = Path(directory)
        store = output / 'store'
        run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--',
             'cook', 'tests/water/assets', str(store)])
        env = dict(os.environ, THRUM_WATER_PROOF=mode, THRUM_ASSET_STORE=str(store),
                   THRUM_WATER_OUTPUT=str(output), THRUM_REQUIRE_GPU='1')
        if arm:
            env['THRUM_WATER_SURF_ARM'] = arm
        run(['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
             '--test', 'it', 'proof_gpu::', '--', '--nocapture'], env=env)
        record = json.loads((output / (mode + '.json')).read_text())
    record.update(commit=revision, host=platform.platform(), load_before=load_before,
                  load=run(['uptime'], capture_output=True, text=True).stdout.strip(),
                  recipe='portable' if env.get('THRUM_WATER_RECIPE') == 'portable' else 'native')
    return record


def save_surf_record(record, path):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=path.parent, prefix='surf-record-') as directory:
        staged = Path(directory) / path.name
        staged.write_text(json.dumps(record, indent=2) + '\n')
        staged.replace(path)


def late_stations_by_interval(arm, maximum_age):
    ticks = arm['ticks']
    batches = arm['batches']
    assert len(batches) == ticks
    assert len(arm['views']) == arm['frames_submitted']
    assert sum('completed_s' in view for view in arm['views']) == arm['frames_completed']
    counts = [0] * (maximum_age + 1)
    late = dict(before_submission=0, between_submission_and_publication=0, after_publication=0)
    refusals = {event['tick']: event for event in arm['tick_refusals']}
    for index, batch in enumerate(batches):
        posted = batch['posted']
        assert posted == batches[0]['posted'] + index
        submitted, published = batch['submitted'], batch['published']
        assert submitted is None or submitted >= posted
        assert published is None or submitted is not None and published >= submitted
        if submitted is None or submitted > posted:
            batch['refusal'] = refusals.get(posted, 'no submission at the posting tick')
        assert len(batch['first_drains']) == 8
        for delivered in batch['first_drains']:
            if delivered is not None:
                assert published is not None and delivered >= published
                counts[delivered - posted] += 6
            if delivered is None or delivered - posted > 2:
                # Publication records the latest tick whose drain had begun.
                if submitted != posted:
                    interval = 'before_submission'
                elif published is None or published >= posted + 2:
                    interval = 'between_submission_and_publication'
                else:
                    interval = 'after_publication'
                late[interval] += 6
    assert counts == arm['age']
    assert sum(late.values()) == 48 * ticks - sum(counts[1:3])
    return late


def measure_surf_running(arm_name=None):
    record = measure_surf_arm('surf-running', arm_name)
    assert record['target'] == 'mac-metal'
    assert record['step_hz'] == 60 and 0 < record['maximum_age'] <= 8
    problems = []
    for name in (('open_water',) if arm_name else ('open_water', 'breakers')):
        arm = record[name]
        ticks = arm['ticks']
        assert ticks >= 600 and arm['extent'] == record['extent']
        assert arm['wall_seconds'] >= ticks / record['step_hz']
        assert arm['frames_completed'] > 0
        view_times = arm['view_completion_ms']
        assert len(view_times) == arm['frames_completed']
        arm['view_completion_summary_ms'] = {
            'median': statistics.median(view_times), 'max': max(view_times),
        }
        assert len(arm['age']) == record['maximum_age'] + 1 and arm['age'][0] == 0
        expected = 48 * ticks
        arm['delivery_share'] = {
            'one': arm['age'][1] / expected, 'two': arm['age'][2] / expected,
            'older': sum(arm['age'][3:]) / expected, 'not_drained': (expected - sum(arm['age'])) / expected,
        }
        if arm['delivery_share']['one'] + arm['delivery_share']['two'] < 0.90:
            problems.append(f"{name} missed the 90% window: {arm['delivery_share']}")
        for key in ('fallback', 'unavailable', 'blocking_reads', 'refused'):
            if arm[key]:
                problems.append(f"{name} reported {arm[key]} {key}")
        nodes = arm['nodes']
        if len(nodes) != ticks:
            problems.append(f"{name} recorded {len(nodes)} node counts for {ticks} ticks")
        if name == 'breakers':
            if arm['completed_batch_ticks'] != ticks or not all(coarse > 0 and fine > 0 for coarse, fine in nodes):
                problems.append('breakers did not show cuts on every measured tick')
        elif arm['completed_cut_nodes'] != [0, 0]:
            problems.append('open water unexpectedly made cuts')
        arm['node_summary'] = {
            phase: {'min': min(column), 'mean': statistics.mean(column), 'max': max(column)}
            for phase, column in zip(('coarse', 'fine'), zip(*nodes), strict=True)
        }
        arm['late_stations_by_interval'] = late_stations_by_interval(arm, record['maximum_age'])
    if arm_name:
        record['problems'] = problems
        path = WORKING / 'WP21/surf-running-open-water.json'
        save_surf_record(record, path)
        assert not problems, '; '.join(problems) + f" ({path.relative_to(ROOT)})"
        print(f'PASS wall-clock Metal open-water query: {path.relative_to(ROOT)}')
        return
    for witness in record['witness']:
        if len(witness['stations']) != 48 or witness['max_error_m'] > record['tolerance_m']:
            problems.append(f"model agreement failed at measured post {witness['post_index']}: "
                            f"{len(witness['stations'])} stations, {witness['max_error_m']} m error")
    assert len(record['witness']) == 3
    control, surf = (record[name] for name in ('open_water', 'breakers'))
    control_late, surf_late = (arm['delivery_share']['older'] + arm['delivery_share']['not_drained']
                              for arm in (control, surf))
    record['investigations'] = []
    if surf_late > control_late:
        comparison_keys = ('delivery_share', 'node_summary', 'busy', 'dropped_views',
                           'view_completion_summary_ms', 'late_stations_by_interval')
        record['investigations'].append({
            'wire': 'breakers later than open water',
            'open_water': {key: control[key] for key in comparison_keys},
            'breakers': {key: surf[key] for key in comparison_keys},
        })
    record['problems'] = problems
    path = WORKING / 'WP19/surf-running.json'
    save_surf_record(record, path)
    assert not problems, '; '.join(problems) + f" ({path.relative_to(ROOT)})"
    print(f'PASS paired wall-clock Metal surf query: {path.relative_to(ROOT)}')


def measured_cache_ms(value, source, phase):
    if type(value) not in (int, float) or not math.isfinite(value) or value < 0:
        raise ValueError(f'{source}: missing or invalid surf field cache timing for {phase}: {value!r}')
    return value


def surf_cache_investigation(record, table, wp13):
    history = water_review.prior(SURF_CACHE_INVESTIGATION)
    assert all(record[key] == history[key] for key in ('camera', 'extent', 'wind'))
    work = record['cache_work']
    assert work['texels_per_full_cell_stage'] == 56 and work['texels_per_lag_cell_stage'] == 48
    footprints = {'own_cell', 'swash_contour', 'across_cell_edge', 'ring_edge', 'previous_stage', 'distant_lattice'}
    for state in ('stable_stage', 'moved_stage'):
        frame = work[state]
        for domain in ('mesh', 'distant_lattice'):
            evaluated, allocated = (frame[domain][key] for key in ('evaluated', 'allocated'))
            assert type(evaluated) is int and type(allocated) is int and 0 < evaluated <= allocated
        assert frame['texels'].keys() == footprints
        assert all(type(count) is int and count >= 0 for count in frame['texels'].values())
    assert work['stable_stage']['texels']['previous_stage'] == 0
    assert work['moved_stage']['texels']['previous_stage'] > 0
    ablations = history['ablations']
    assert ablations.keys() == {'unmodified', 'without_table_reads', 'half_components', 'half_nodes'}
    label = 'surf field cache'
    timings = {}
    for phase in ('step', 'repeat'):
        pre_change = {}
        for name, variant in ablations.items():
            samples = variant['cache_samples_ms'].get(phase)
            if not isinstance(samples, list) or len(samples) != 12:
                raise ValueError(f'{name}: expected 12 pre-change cache measurements for {phase}')
            pre_change[name] = statistics.median(measured_cache_ms(ms, name, phase) for ms in samples)
        timings[phase] = {
            'current': measured_cache_ms(table['surf'][phase]['passes_ms'].get(label), 'current', phase),
            'wp13': measured_cache_ms(wp13['summary']['surf'][phase]['passes_ms'].get(label), 'WP13', phase),
            'wp19_review_fix': measured_cache_ms(history['wp19_review_fix']['cache_ms'].get(phase),
                                                 'WP19 review fix', phase),
            'pre_change': pre_change,
        }
    return {
        'wire': 'surf field cache cost',
        'history': history,
        'cache_ms': timings,
        'changes': [
            'Read packed lag layers by sector pair and share the exposure layer across two pairs. The component loop performs no shore-table texture loads.',
            'Prepare the wave and shore parameters for both presentations in one component loop at equal stage. Read the previous stage separately when it changes.',
            'Skip mesh nodes outside the displaced triangle and normal footprint and nodes inside undrawn ring holes. Use only the coarser nodes at a ring edge. Retain the distant lattice cull.',
        ],
        'work': work,
    }


def surf_pass_investigation(label, phase, arms):
    samples_by_arm = {}
    for name, arm in arms.items():
        samples = [ms for frame in arm['frames'] if frame['tick_frame'] == (phase == 'step')
                   for key, ms in frame['passes_ms'].items() if key.rsplit(': ', 1)[-1] == label]
        if samples:
            samples_by_arm[name] = dict(count=len(samples), low_ms=min(samples),
                                        median_ms=statistics.median(samples), high_ms=max(samples))
    return dict(arms=samples_by_arm)


def measure_surf():
    record = measure_surf_arm('surf-cost')
    prior = water_review.prior(SURF_HISTORY)
    wp13 = water_review.prior(WP13_SURF)
    assert record['target'] == 'mac-metal' and record['extent'] == prior['extent'] == [2560, 1440]
    assert record['capture'] is False and record['camera'] == prior['camera']
    assert record['wind'] == prior['wind'] == 'Gale'
    assert record['camera'] == wp13['camera'] and record['extent'] == wp13['extent']
    record.update(prior=prior, wp13=wp13,
                  comparison='The current arms and WP13 share the camera, gale forcing and extent. '
                             'The M7 reference used the earlier swell forcing.')
    arms = dict(zip(('surf', 'surf-disabled', 'water-absent'), record['arms'], strict=True))
    control = arms['surf-disabled']['frames']
    phases = [(f['tick'], f['alpha']) for f in control]
    table = {}
    query_frames = {}
    for (name, arm), (water, surf) in zip(arms.items(), ((True, True), (True, False), (False, False)), strict=True):
        assert (arm['water'], arm['surf']) == (water, surf)
        assert [(f['tick'], f['alpha']) for f in arm['frames']] == phases
        resources = dict(arm['resources'])
        for key in ('surf lags', 'surf exposures'):
            assert (resources.get(key, 0) > 0) == surf
        cut_scratch = resources.get('water query coarse lattice', 0)
        assert (cut_scratch > 0) == surf
        table[name] = wake_summary(arm['frames'])
        for frame in arm['frames']:
            labels = frame['passes_ms']
            if frame['gpu_ms'] is not None:
                assert any(label.endswith('surf field cache') for label in labels) == surf
            if 'fleet_query' in frame:
                assert name not in query_frames and frame['tick_frame']
                assert frame['fleet_query']['floats'] == 8 and frame['fleet_query']['stations'] == 48
                counts = frame['fleet_query']
                assert counts['cut_nodes'] == counts['coarse_nodes'] + counts['fine_nodes']
                assert (counts['coarse_nodes'] > 0) == (counts['fine_nodes'] > 0) == surf
                if surf:
                    # Coarse nodes alone occupy one 16-byte record each. The
                    # retained allocation also includes the jobs and fine work.
                    assert cut_scratch >= 16 * counts['coarse_nodes'], (
                        f'{cut_scratch} scratch bytes cannot hold {counts["coarse_nodes"]} coarse nodes')
                query_frames[name] = frame['fleet_query']
                elapsed = next((value for label, value in labels.items()
                                if label.endswith('water body query')), None)
                if elapsed is None and frame['gpu_ms'] is not None:
                    raise ValueError(f'{name} query timestamp unavailable')
                query_frames[name]['gpu_ms'] = elapsed
    assert set(query_frames) == {'surf', 'surf-disabled'}
    record['query'] = query_frames
    record['summary'] = table
    investigations = [surf_cache_investigation(record, table, wp13)]
    for phase in ('step', 'repeat'):
        treatment = table['surf'][phase]
        paired = table['surf-disabled'][phase]
        old = prior['summary']['foam'][phase]
        previous = wp13['summary']['surf'][phase]
        if max(treatment['completion_upper_ms'], treatment['gpu_ms'] or 0) > 1000 / 120:
            investigations.append({
                'wire': '120 Hz interval', 'phase': phase,
                'arms': {name: {k: rows[phase][k] for k in ('gpu_ms', 'completion_upper_ms')}
                         for name, rows in table.items()},
                'surf_cache_ms': treatment['passes_ms'].get('surf field cache'),
                'largest_passes': {name: sorted(rows[phase]['passes_ms'].items(),
                                                key=lambda item: item[1], reverse=True)[:5]
                                   for name, rows in table.items()},
            })
        if any(rows[phase]['timestamped_samples'] != rows[phase]['samples'] for rows in table.values()):
            investigations.append({
                'wire': 'timestamp availability', 'phase': phase,
                'faults': {name: sorted({str(f.get('timing_fault')) for f in arm['frames']
                                         if f['gpu_ms'] is None and f['tick_frame'] == (phase == 'step')})
                           for name, arm in arms.items()},
            })
        for label, elapsed in treatment['passes_ms'].items():
            for baseline, row in (('surf-disabled', paired), ('M7', old), ('WP13', previous)):
                before = row['passes_ms'].get(label, 0)
                if before > 0 and elapsed >= 1.25 * before:
                    investigations.append({
                        'wire': '25 percent pass increase', 'phase': phase, 'pass': label,
                        'baseline': baseline, 'before_ms': before, 'current_ms': elapsed,
                        **surf_pass_investigation(label, phase, arms),
                    })
    if (query_frames['surf']['gpu_ms'] or 0) > 0.1:
        investigations.append({
            'wire': 'body query time', 'arms': query_frames, 'wp13_query': wp13['query'],
        })
    record['investigations'] = investigations
    path = RECORDS['surf']
    save_surf_record(record, path)
    return record


def optics_key(view):
    return f"{view['view']}/{view['wind']}/{view['body_count']}"


def optics_summary(data, states):
    assert data['target'] == 'mac-metal' and data['extent'] == [2560, 1440]
    assert data['capture'] is False and data['commit']
    views = {optics_key(view): view for view in data['views']}
    expected = {f'sea/{wind}/{count}' for wind in ('Calm', 'Gale') for count in (0, 1, 9)}
    assert views.keys() == expected | {'lake/Calm/None'}
    summary = {}
    for named, view in views.items():
        arms = {row['enabled']: row for row in view['arms']}
        assert arms.keys() == states
        sources = None
        observed_view = None
        summary[named] = {}
        for enabled, arm in arms.items():
            frames = arm['frames']
            timeline = [(frame['tick'], frame['alpha']) for frame in frames]
            assert sources is None or sources == timeline
            sources = timeline
            if view['body_count'] is not None:
                witness = arm['visibility']
                assert len(witness['fleet_centres_ndc']) == view['body_count'], named
                plane = witness['separating_plane']
                assert 0 <= plane < 6 and len(witness['caster_clip_corners']) == 8
                for x, y, z, w in witness['caster_clip_corners']:
                    assert (w+x, w-x, w+y, w-y, z, w-z)[plane] < 0, named
                assert all(-1 < x < 1 and -1 < y < 1 and 0 < z < 1
                           for x, y, z in witness['fleet_centres_ndc']), named
                assert observed_view is None or observed_view == witness, named
                observed_view = witness
            phases = wake_summary(frames)
            for row in phases.values():
                assert row['timestamped_samples'] > 0, f'{named}: {arm["timing"]}'
                assert 'water surface' in row['passes_ms']
                capture_needed = enabled and view['body_count'] != 0
                assert ('water gather' in row['passes_ms']) == capture_needed, named
            summary[named]['optics' if enabled else 'control'] = phases
    return summary


def measure_optics(action):
    output = ROOT / 'tmp/wp8/paired-cost'
    output.mkdir(parents=True, exist_ok=True)
    store = output / 'store'
    run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--',
         'cook', 'tests/water/assets', str(store)])
    commit = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    env = dict(os.environ, THRUM_WATER_PROOF='optics-cost', THRUM_WATER_COMMIT=commit,
               THRUM_WATER_OUTPUT=str(output), THRUM_ASSET_STORE=str(store))
    env['THRUM_WATER_OPTICS_COST_ARM'] = 'prior' if action == 'record' else 'paired'
    run(['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
         '--test', 'it', 'proof_gpu::'], env=env)
    data = json.loads((output / 'optics-cost.json').read_text())
    data['host'] = platform.platform()
    data['load'] = run(['uptime'], capture_output=True, text=True).stdout.strip()
    data['summary'] = optics_summary(data, {False} if action == 'record' else {False, True})
    destination = WORKING / 'WP8'
    destination.mkdir(parents=True, exist_ok=True)
    if action == 'record':
        path = destination / f'optics-cost-prior-{commit[:12]}.json'
    else:
        prior = water_review.prior(RECORDS['optics'])
        data['prior_record'] = str(RECORDS['optics'].relative_to(ROOT))
        data['prior_summary'] = optics_summary(prior, {False})
        data['investigations'] = optics_investigations(data['summary'], data['prior_summary'])
        path = destination / f'optics-cost-{commit[:12]}.json'
    path.write_text(json.dumps(data, indent=2) + '\n')
    return data


def optics_investigations(summary, prior):
    investigations = []
    for view, pair in summary.items():
        for phase, current in pair['optics'].items():
            control = pair['control'][phase]
            historical = prior[view]['control'][phase]
            surface = current['passes_ms']['water surface']
            unchanged_surface = control['passes_ms']['water surface']
            gather = current['passes_ms'].get('water gather', 0.0)
            facts = dict(view=view, phase=phase, surface_ms=surface, gather_ms=gather,
                         rays_and_composition_delta_ms=surface-unchanged_surface,
                         control_surface_ms=unchanged_surface,
                         prior_surface_ms=historical['passes_ms']['water surface'],
                         completion_upper_ms=current['completion_upper_ms'],
                         paired_completion_upper_ms=control['completion_upper_ms'])
            for arm, row in (('optics', current), ('control', control)):
                if row['timestamped_samples'] != row['samples']:
                    investigations.append(dict(facts, wire='timestamp batch rejected', arm=arm))
            if max(current['gpu_ms'], current['completion_upper_ms']) > 1000 / 120:
                investigations.append(dict(facts, wire='frame exceeds one refresh interval'))
            for name, value in current['passes_ms'].items():
                previous = historical['passes_ms'].get(name)
                if previous is not None and value >= previous * 1.25:
                    investigations.append(dict(facts, wire='pass grows by at least 25% from the prior view',
                        pass_name=name, prior_ms=previous, current_ms=value,
                        paired_ms=control['passes_ms'].get(name)))
    return investigations


def dive_summary(record, location):
    assert record['target'] == 'mac-metal' and record['extent'] == [2560, 1440]
    assert record['capture'] is False and record['commit']
    assert record['location'] == location and record['wind'] == 'Calm'
    summary = {}
    expected = {'above': -2.0, 'half': 0.0, 'under': 2.0}
    assert len(record['views']) == len(expected)
    for view in record['views']:
        name = view['view']
        assert name not in summary and view['depth_m'] == expected[name]
        frames = view['frames']
        assert len(frames) == 12
        timed = timed_frames(frames)
        passes = {}
        for frame in timed:
            assert any(label.endswith(': water surface') for label in frame['passes_ms'])
            assert any(label.endswith(': water gather') for label in frame['passes_ms'])
            for label, elapsed in frame['passes_ms'].items():
                passes.setdefault(label, []).append(elapsed)
        terms = {label: statistics.median(passes[label]) for label in sorted(passes)}
        summary[name] = {'samples': len(frames), 'timestamped_samples': len(timed), 'gpu_ms': statistics.median(f['gpu_ms'] for f in timed),
                         'cpu_wall_ms': statistics.median(f['cpu_wall_ms'] for f in frames),
                         'pass_samples': {label: len(passes[label]) for label in terms},
                         'passes_ms': terms}
    return summary


def dive_investigations(summary, prior):
    investigations = []
    above = summary['above']
    prior_passes = {comparable_pass(label): (label, duration)
                    for label, duration in prior['passes_ms'].items()}
    above_passes = {comparable_pass(label): duration for label, duration in above['passes_ms'].items()}
    for view, current in summary.items():
        water = {comparable_pass(key): duration for key, duration in current['passes_ms'].items()
                 if key.endswith((': water gather', ': water surface'))}
        facts = dict(view=view, gpu_ms=current['gpu_ms'], above_gpu_ms=above['gpu_ms'],
                     prior_above_gpu_ms=prior['gpu_ms'], cpu_wall_ms=current['cpu_wall_ms'],
                     water_gather_ms=water['water gather'], water_surface_ms=water['water surface'])
        if current.get('timestamped_samples') != current.get('samples'):
            investigations.append(dict(facts, wire='missing pass timestamps'))
        if current['gpu_ms'] > 1000 / 120:
            largest = max(current['passes_ms'], key=current['passes_ms'].get)
            investigations.append(dict(facts, wire='GPU pass sum exceeds one refresh interval',
                largest_pass=largest, largest_ms=current['passes_ms'][largest]))
        for label, value in current['passes_ms'].items():
            name = comparable_pass(label)
            historical = prior_passes.get(name)
            if historical is not None and historical[1] > 0 and value >= historical[1] * 1.25:
                prior_label, previous = historical
                investigations.append(dict(facts, wire='pass grows at least 25% from the prior above view',
                    pass_name=label, prior_pass_name=prior_label, prior_ms=previous, current_ms=value,
                    paired_above_ms=above_passes.get(name)))
    return investigations


def dive_wake_summary(record, commit):
    assert record['target'] == 'mac-metal' and record['extent'] == [2560, 1440]
    assert record['capture'] is False and record['commit'] == commit
    assert record['height_m'] == 5.0 and record['speed_mps'] == 6.0 and record['wind'] == 'Calm'
    assert [arm['live'] for arm in record['arms']] == [False, True]
    summary = {}
    for arm in record['arms']:
        frames = arm['frames']
        assert len(frames) == 12 and all(frame['completion_upper_ms'] > 0 for frame in frames)
        assert all(frame['underwater_admitted'] is arm['live'] for frame in frames)
        timed = timed_frames(frames)
        terms = {}
        for frame in timed:
            passes = frame['passes_ms']
            assert any(label.endswith(': water surface') for label in passes)
            assert any(label.endswith(': water lens cut') for label in passes) == arm['live']
            if arm['live']:
                assert any(label.endswith(': water gather') for label in passes)
            for label, elapsed in passes.items():
                terms.setdefault(label, []).append(elapsed)
        summary['live' if arm['live'] else 'clear'] = {
            'gpu_ms': statistics.median(frame['gpu_ms'] for frame in timed) if timed else None,
            'cpu_wall_ms': statistics.median(frame['cpu_wall_ms'] for frame in frames),
            'completion_upper_ms': statistics.median(frame['completion_upper_ms'] for frame in frames),
            'timestamped_samples': len(timed),
            'timing_stats': arm['timing_stats'],
            'passes_ms': {label: statistics.median(samples) for label, samples in terms.items()},
        }
    clear, live = summary['clear'], summary['live']
    investigations = []
    for arm, measurement in summary.items():
        if measurement['timestamped_samples'] != 12:
            investigations.append(dict(arm=arm, wire='missing pass timestamps',
                timing_stats=measurement['timing_stats']))
        if max(measurement['gpu_ms'] or 0.0, measurement['completion_upper_ms']) > 1000 / 120:
            largest = max(measurement['passes_ms'], key=measurement['passes_ms'].get, default=None)
            investigations.append(dict(arm=arm, wire='measured frame or completion bracket exceeds one refresh interval',
                gpu_ms=measurement['gpu_ms'], largest_pass=largest,
                largest_ms=measurement['passes_ms'].get(largest),
                completion_upper_ms=measurement['completion_upper_ms']))
    for label, current in live['passes_ms'].items():
        previous = clear['passes_ms'].get(label)
        if previous is None or current >= 1.25 * previous:
            investigations.append(dict(arm='live', wire='additional pass or at least 25% growth',
                pass_name=label, clear_ms=previous, live_ms=current))
    return dict(record=record, summary=summary, investigations=investigations)


def measure_dive(action):
    prior = None if action == 'record' else water_review.prior(RECORDS['under'])
    if prior is not None:
        assert prior['extent'] == [2560, 1440] and prior['target'] == 'mac-metal'
        assert prior['capture'] is False and prior['wind'] == 'Calm'
        assert set(prior['locations']) == {'lake', 'sea'}
    commit = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    proof = ['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
             '--test', 'it', 'proof_gpu::']
    scratch = ROOT / 'tmp/waters-wp15'
    scratch.mkdir(parents=True, exist_ok=True)
    locations = {}
    wake = None
    with tempfile.TemporaryDirectory(prefix='dive-cost-', dir=scratch) as staging:
        store = Path(staging) / 'store'
        run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--',
             'cook', 'tests/water/assets', str(store)])
        env = dict(os.environ, THRUM_WATER_PROOF='dive-cost', THRUM_WATER_COMMIT=commit,
                   THRUM_WATER_OUTPUT=staging, THRUM_ASSET_STORE=str(store),
                   THRUM_REQUIRE_GPU='1', THRUM_WATER_DIVE='calm')
        for location in ('lake', 'sea'):
            run(proof, env=dict(env, THRUM_WATER_LOCATION=location))
            inputs = json.loads((Path(staging) / f'{location}-dive-cost.json').read_text())
            summary = dive_summary(inputs, location)
            locations[location] = {'commit': commit, 'above': summary['above']}
            if prior is not None:
                history = prior['locations'][location]
                assert history['commit'] and history['above']['samples'] == 12
                locations[location].update(views=inputs['views'], summary=summary, prior=history,
                    investigations=dive_investigations(summary, history['above']))
        if prior is not None:
            run(proof, env=dict(env, THRUM_WATER_PROOF='dive-wake-cost'))
            wake = dive_wake_summary(json.loads((Path(staging) / 'wake-dive-cost.json').read_text()), commit)
    record = dict(commit=commit, extent=[2560, 1440], target='mac-metal', capture=False, wind='Calm',
                  host=platform.platform(), load=run(['uptime'], capture_output=True, text=True).stdout.strip(),
                  locations=locations)
    if wake is not None:
        record['wake'] = wake
    destination = WORKING / 'WP15'
    destination.mkdir(parents=True, exist_ok=True)
    path = destination / f'dive-cost{"-prior" if prior is None else ""}-{commit[:12]}.json'
    path.write_text(json.dumps(record, indent=2) + '\n')
    return record



def under_light_summary(record, enabled):
    assert record['target'] == 'mac-metal' and record['extent'] == [2560, 1440]
    assert record['capture'] is False and record['under_light'] is enabled
    depth, pitch = (-2.0, -73.0) if record['location'] == 'swash' else (3.0, 0.0)
    assert record['depth_m'] == depth and record['pitch_degrees'] == pitch
    assert record['wind'] == 'Trade' and len(record['frames']) == 12
    passes = {}
    timed = timed_frames(record['frames'])
    for frame in timed:
        assert frame['gpu_ms'] > 0.0
        for label, elapsed in frame['passes_ms'].items():
            passes.setdefault(comparable_pass(label), []).append(elapsed)
    assert ('water caustic rung 1' in passes) is enabled
    if record['location'] != 'swash' or not enabled:
        assert ('underwater Sun shafts' in passes) is enabled, (record['location'], enabled, passes.keys())
    if enabled:
        assert 'water caustic columns' in passes
    shaft_pass = 'capability disabled'
    if enabled:
        shaft_pass = 'measured' if 'underwater Sun shafts' in passes else 'dry lens above the beach'
    return dict(gpu_ms=statistics.median(frame['gpu_ms'] for frame in timed),
                passes_ms={name: statistics.median(samples) for name, samples in passes.items()},
                samples_by_pass={name: len(samples) for name, samples in passes.items()},
                shafts=shaft_pass)


def under_light_samples(arm, name):
    timings = []
    for record in arm:
        step, repeat = [], []
        for frame in timed_frames(record['frames']):
            group = step if frame['tick_frame'] else repeat
            group.extend(value for label, value in frame['passes_ms'].items()
                         if comparable_pass(label) == name)
        samples = step + repeat
        if samples:
            timings.append(dict(median_ms=statistics.median(samples),
                                range_ms=[min(samples), max(samples)],
                                step_ms=statistics.median(step) if step else None,
                                repeat_ms=statistics.median(repeat) if repeat else None))
    return timings


def under_light_investigations(arms, historical):
    rows = []
    on = arms['enabled'][0]['summary']
    off = arms['disabled'][0]['summary']
    previous = historical['summary']
    new_passes = {name: value for name, value in on['passes_ms'].items()
                  if name.startswith('water caustic ') or name == 'underwater Sun shafts'}
    cohorts = {name: [batch['record'] for batch in batches] for name, batches in arms.items()}
    cohorts['wp15'] = [historical['record']]
    for name, batches in arms.items():
        for index, batch in enumerate(batches):
            rows.extend(timestamp_gaps(batch['record']['frames'], arm=name, batch=index))
        times = [batch['summary']['gpu_ms'] for batch in batches]
        if max(times) > 1000 / 120:
            rows.append(dict(wire='GPU pass sum exceeds one refresh interval', arm=name,
                             batch_medians_ms=times, wp15_ms=previous['gpu_ms'],
                             same_revision_off_ms=off['gpu_ms'], under_light_passes_ms=new_passes,
                             longest_passes=sorted(batches[0]['summary']['passes_ms'].items(),
                                                   key=lambda pair: -pair[1])[:5]))
    for name, added in on['passes_ms'].items():
        current = under_light_samples(cohorts['enabled'], name)
        for baseline, summary in (('disabled', off), ('wp15', previous)):
            reference = under_light_samples(cohorts[baseline], name)
            if not reference:
                continue
            old = summary['passes_ms'][name]
            paired = reference if baseline == 'disabled' else reference * len(current)
            if not any(after['median_ms'] >= before['median_ms'] * 1.25 > 0
                       for after, before in zip(current, paired, strict=True)):
                continue
            disabled = under_light_samples(cohorts['disabled'], name)
            rows.append(dict(wire='Matched pass costs at least 25% more', pass_name=name,
                             baseline=baseline, with_light_ms=added, baseline_ms=old,
                             measurements=dict(enabled=current, disabled=disabled, baseline=reference),
                             sample_comparison='Each cohort retains tick-step and repeated-tick medians with the full frame range.'))
    return rows


def measure_under_light():
    commit = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    prior = water_review.prior(RECORDS['under-light'])
    scratch = ROOT / 'tmp/waters-wp16'
    scratch.mkdir(parents=True, exist_ok=True)
    sites = {}
    with tempfile.TemporaryDirectory(prefix='under-light-cost-', dir=scratch) as staging:
        store = Path(staging) / 'store'
        run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--',
             'cook', 'tests/water/assets', str(store)])
        proof = ['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
                 '--test', 'it', 'proof_gpu::']
        env = dict(os.environ, THRUM_WATER_PROOF='under-light-cost', THRUM_WATER_COMMIT=commit,
                   THRUM_WATER_OUTPUT=staging, THRUM_ASSET_STORE=str(store), THRUM_REQUIRE_GPU='1',
                   THRUM_WATER_DIVE='trade')
        for site in ('sea', 'lake', 'swash'):
            arms = {'disabled': [], 'enabled': []}
            for enabled in (False, True, True, False):
                load = run(['uptime'], capture_output=True, text=True).stdout.strip()
                run(proof, env=dict(env, THRUM_WATER_LOCATION=site,
                                    THRUM_WATER_UNDER_LIGHT_ARM='on' if enabled else 'off'))
                record = json.loads((Path(staging) / f'{site}-{str(enabled).lower()}.json').read_text())
                arm = 'enabled' if enabled else 'disabled'
                arms[arm].append(dict(record=record, summary=under_light_summary(record, enabled), load=load))
            historical = prior['locations'][site]
            assert historical['commit'] == prior['commit'] and prior['commit'] != commit
            history = dict(record=historical, summary=under_light_summary(historical, False))
            for batches in arms.values():
                for batch in batches:
                    row = batch['record']
                    assert all(row[field] == historical[field] for field in (
                        'location', 'wind', 'extent', 'depth_m', 'pitch_degrees', 'capture'))
                    for field in ('camera_position_m', 'camera_forward'):
                        assert all(abs(a - b) < 0.001 for a, b in zip(row[field], historical[field], strict=True))
            sites[site] = dict(arms=arms, prior_wp15=history,
                               investigations=under_light_investigations(arms, history))
    destination = WORKING / 'WP16'
    destination.mkdir(parents=True, exist_ok=True)
    path = destination / f'under-light-cost-{commit[:12]}.json'
    path.write_text(json.dumps(dict(commit=commit, target='mac-metal', extent=[2560, 1440],
                                    host=platform.platform(), wp15_provenance=prior['provenance'],
                                    locations=sites), indent=2) + '\n')
    return json.loads(path.read_text())


def shallow_beams_metrics(take, shafts):
    summary = under_light_summary(take, True)
    for frame in take['frames']:
        assert all(math.isfinite(value) and value >= 0 for value in frame['passes_ms'].values())
    totals = [sum(value for label, value in frame['passes_ms'].items()
                  if comparable_pass(label) in shafts) for frame in timed_frames(take['frames'])]
    assert min(totals) > 0, 'The signed shafts pass must have timings on every frame'
    return {**summary['passes_ms'], 'all shafts passes': statistics.median(totals),
            'timed frame GPU pass sum': summary['gpu_ms']}


def shallow_beams_compare(baseline, enabled, disabled, refresh_hz, shafts, changed):
    old_takes = [shallow_beams_metrics(take, {'underwater Sun shafts'}) for take in baseline]
    new_takes = [shallow_beams_metrics(take, shafts) for take in enabled]
    off_takes = [under_light_summary(take, False) for take in disabled]
    for previous, current, off in zip(baseline, enabled, disabled, strict=True):
        for field in ('location', 'extent', 'wind', 'depth_m', 'pitch_degrees',
                      'camera_position_m', 'camera_forward'):
            assert previous[field] == current[field] == off[field], f'Mismatched shallow beams cost view: {field}'
        assert current['commit'] == off['commit'], 'Mismatched shallow beams light-on and light-off revisions'
    limit = 1000 / refresh_hz
    over_budget = [
        dict(arm=arm, take=take_index, frame=frame_index, gpu_ms=frame['gpu_ms'],
             longest_passes=sorted(frame['passes_ms'].items(), key=lambda pair: -pair[1])[:5])
        for arm, takes in (('on', enabled), ('off', disabled))
        for take_index, take in enumerate(takes)
        for frame_index, frame in enumerate(take['frames'])
        if frame.get('gpu_ms') is not None and frame['gpu_ms'] > limit
    ]
    rows = {}
    investigations = {}
    for name in sorted(set().union(*old_takes, *new_takes)):
        old = [take[name] for take in old_takes if name in take]
        new = [take[name] for take in new_takes if name in take]
        rows[name] = dict(wp16_ms=old or None, current_ms=new or None,
                          change=changed.get(name, 'added' if not old else 'removed' if not new else None))
        frame_sum = name == 'timed frame GPU pass sum'
        if frame_sum:
            if over_budget:
                investigations[name] = dict(limit_ms=limit, frames=over_budget,
                    shafts_ms=[take['all shafts passes'] for take in new_takes],
                    paired_light_off_ms=[take['gpu_ms'] for take in off_takes])
        elif old and new and max(new) >= 1.25 * statistics.median(old) > 0:
            off = [take['passes_ms'].get(name) for take in off_takes]
            investigations[name] = dict(reference_ms=statistics.median(old), paired_light_off_ms=off,
                remedy_change=rows[name]['change'])
    trips = {name for name, row in rows.items() if row['current_ms'] and (
        bool(over_budget) if name == 'timed frame GPU pass sum' else
        row['wp16_ms'] and max(row['current_ms']) >= 1.25 * statistics.median(row['wp16_ms']) > 0)}
    assert trips == investigations.keys()
    for arm, takes in (('on', enabled), ('off', disabled)):
        for index, take in enumerate(takes):
            for gap in timestamp_gaps(take['frames']):
                investigations[f'{arm} take {index} missing pass timestamps'] = gap
    return dict(passes=rows, tripped_wires=sorted(investigations), investigations=investigations)


def measure_shallow_beams():
    prior = water_review.prior(RECORDS['shallow-beams'])
    commit = run(['git', 'rev-parse', 'HEAD'], capture_output=True, text=True).stdout.strip()
    assert prior['commit'] and set(prior['locations']) == {'lake', 'sea'}
    sites = {}
    scratch = ROOT / 'tmp/waters-wp26'
    scratch.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='shallow-beams-cost-', dir=scratch) as directory:
        staging = Path(directory)
        store = staging / 'store'
        run(['cargo', 'run', '--release', '--locked', '--offline', '-p', 'thrum-cook', '--',
             'cook', 'tests/water/assets', str(store)])
        proof = ['cargo', 'test', '--release', '--locked', '--offline', '-p', 'water-scene',
                 '--test', 'it', 'proof_gpu::']
        env = dict(os.environ, THRUM_WATER_PROOF='under-light-cost', THRUM_WATER_COMMIT=commit,
                   THRUM_WATER_OUTPUT=staging, THRUM_ASSET_STORE=str(store), THRUM_REQUIRE_GPU='1',
                   THRUM_WATER_DIVE='trade')
        for site in ('lake', 'sea'):
            baseline = prior['locations'][site]
            assert len(baseline) == 2 and all(take['commit'] == prior['commit'] for take in baseline)
            arms = {'on': [], 'off': []}
            for arm in ('off', 'on', 'on', 'off'):
                run(proof, env=dict(env, THRUM_WATER_LOCATION=site, THRUM_WATER_UNDER_LIGHT_ARM=arm))
                take = json.loads((staging / f'{site}-{str(arm == "on").lower()}.json').read_text())
                take['load'] = run(['uptime'], capture_output=True, text=True).stdout.strip()
                arms[arm].append(take)
            sites[site] = dict(arms=arms, **shallow_beams_compare(
                baseline, arms['on'], arms['off'], prior['refresh_hz'], {'underwater Sun shafts'}, {}))
    destination = WORKING / 'WP26' / f'shallow-beams-cost-{commit[:12]}.json'
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_text(json.dumps(dict(commit=commit, baseline=prior['commit'],
        fixture=str(RECORDS['shallow-beams'].relative_to(ROOT)), refresh_hz=prior['refresh_hz'],
        target='mac-metal', extent=[2560, 1440], host=platform.platform(), locations=sites), indent=2) + '\n')
    return json.loads(destination.read_text())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action', choices=['record', 'check', 'running'])
    parser.add_argument('--scene', choices=list(RECORDS), required=True)
    parser.add_argument('--arm', choices=['open-water'])
    parser.add_argument('--extent', choices=['showcase'])
    parser.add_argument('--recipes', action='store_true')
    parser.add_argument('--quality', choices=['all'])
    args = parser.parse_args()
    if args.action == 'check':
        options = {key: value for key, value in vars(args).items() if key != 'action'}
        try:
            water_review.check(ROOT, WORKING / 'cost' / args.scene, options,
                               lambda: dispatch(args, parser))
        except ValueError as error:
            raise SystemExit(str(error)) from error
    else:
        dispatch(args, parser)


def dispatch(args, parser):
    if args.quality:
        if (args.scene, args.extent, args.recipes, args.arm) != ('gale', 'showcase', True, None) or args.action == 'running':
            parser.error('--quality all takes the paired Showcase Gale record at each preset')
        return measure_showcase_quality()
    if args.extent or args.recipes:
        if (args.scene, args.extent, args.recipes, args.arm) != ('gale', 'showcase', True, None) or args.action == 'running':
            parser.error('--extent showcase --recipes selects the paired Gale record')
        return measure_showcase_gale()
    if args.arm and args.action != 'running':
        parser.error('--arm is only available for a running proof')
    if args.action == 'running':
        if args.scene != 'surf':
            parser.error('running is only available for surf')
        measure_surf_running(args.arm)
        return
    if args.scene == 'wake':
        return measure_wake()
    if args.scene == 'gale':
        return measure_gale(args.action)
    if args.scene == 'foam':
        return measure_foam()
    if args.scene == 'mirror':
        return mirror_cost()
    if args.scene == 'optics':
        return measure_optics(args.action)
    if args.scene == 'under-light':
        return measure_under_light()
    if args.scene == 'shallow-beams':
        return measure_shallow_beams()
    if args.scene == 'under':
        return measure_dive(args.action)
    if args.scene == 'surf':
        return measure_surf()
    if args.scene == 'rain-moving-boat':
        return rain_moving_boat_cost()
    if args.scene == 'rain-slanted-shelter':
        return rain_slanted_shelter_cost()
    if args.scene == 'rain-all':
        return rain_all_cost()
    if args.scene == 'rain-ground':
        return rain_ground_cost()
    if args.scene == 'rain-footfall':
        return rain_footfall_cost()
    if args.scene == 'rain-rings':
        return rain_rings_cost(args.action)
    if args.scene == 'rain-puddles':
        return rain_yard_cost(args.action)
    record = RECORDS[args.scene]
    data = measure(args.scene)
    validate(data, args.scene)
    if args.scene in ('channel', 'river', 'river-calm', 'river-all', 'fall'):
        record = Path(os.environ.get('THRUM_WATER_OUTPUT', record))
        if record.is_dir():
            record /= f'{args.scene}-cost.json'
        record.parent.mkdir(parents=True, exist_ok=True)
        record.write_text(json.dumps(data, indent=2) + '\n')
    elif args.action == 'record':
        record = WORKING / f'{args.scene}-cost.json'
        record.parent.mkdir(parents=True, exist_ok=True)
        record.write_text(json.dumps(data, indent=2) + '\n')
    else:
        validate(water_review.prior(record), args.scene)
    return data


if __name__ == '__main__':
    main()
