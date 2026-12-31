"""Account for capture-off V1 runs and verify their compact offline baseline."""

import argparse
from copy import deepcopy
from datetime import datetime
from pathlib import Path
import sys

import run_v1_showcase as showcase
from showcase_cost_common import *  # noqa: F403 -- re-export shared cost helpers for callers and tests
from showcase_frames import read_flushed_rows

def negative_controls(data):
    entry = 'mac-apple/valley'
    variants = []
    missing_row = deepcopy(data)
    del missing_row['rows'][entry]
    variants.append(('missing row', missing_row))
    unlike = deepcopy(data)
    unlike['rows'][entry]['1-control']['meta']['output_extent'][0] -= 1
    variants.append(('unlike output workload', unlike))
    static = deepcopy(data)
    static['rows']['mac-portable/valley']['1-control']['workload'][0]['value'][0] = [1158, 749]
    variants.append(('unlike static drawn workload', static))
    sample_mismatch = deepcopy(data)
    sample_mismatch['rows']['mac-portable/valley']['1-detailed']['samples'][0]['extent'] = [1158, 749]
    variants.append(('sample outside its drawn workload', sample_mismatch))
    missing_skip = deepcopy(data)
    run = missing_skip['rows'][entry]['1-detailed']
    name = next(name for name in run['samples'][0]['source_skips'] if name in SHIPPING_ATMOSPHERE)
    run['samples'][0]['source_skips'].remove(name)
    run['compact_account'] = pass_account(run['samples'], run['meta']['gpu_timestamp_quantum_ns'])
    variants.append(('missing declared atmosphere skip', missing_skip))
    for name, value in [('dropped executed entry', None), ('fabricated zero', 0)]:
        changed = deepcopy(data)
        account_row = changed['rows'][entry]['1-detailed']['compact_account']['pass']
        if value is None:
            del account_row['contribution upload']
        else:
            account_row['contribution upload']['measurements_ms'] = distribution([value])
        variants.append((name, changed))
    for name, malformed in variants:
        try:
            verify(malformed)
        except ValueError:
            continue
        raise ValueError(f'Negative control accepted: {name}')


def check(stage, target):
    if stage == 'integrated':
        from showcase_cost_integrated import check_integrated
        check_integrated(target)
        return
    if stage == 'repair':
        from showcase_cost_repair import check_repair
        check_repair(target)
        return
    if stage == 'horizon-decision':
        check_horizon_decision(target)
        return
    if stage == 'frame-headroom':
        from showcase_cost_headroom import check_headroom
        check_headroom(target)
        return
    if stage == 'residual':
        from showcase_cost_headroom import check_paired_cost
        from showcase_cost_residual import check_residual
        check_residual(target)
        check_paired_cost(target)
        return
    if stage == 'first':
        data = read(FIRST_FIXTURE)
        verify_first(data)
        controls = first_negative_controls(data)
        recipes = ('mac-apple', 'mac-portable') if target == 'mac-metal' else ('chrome',)
        for recipe in recipes:
            for scene in ROUTES:
                for name, entry in data['rows'][f'{recipe}/{scene}']['comparison'].items():
                    if 'p50_delta_by_round' in entry:
                        print(f'{recipe}/{scene} {name} ({entry["arm"]}): candidate-parent p50 '
                              f'{entry["p50_delta_by_round"]} p95 {entry["p95_delta_by_round"]} ms, '
                              f'parent repeat spread p50 {entry["p50_parent_repeat_spread"]} ms')
        print(f'PASS: {target} {len(recipes) * 2} rows, parent and candidate complete routes in alternating '
              f'order, the three 16 m outlines removed in every candidate batch, and {controls} rejection controls')
        return
    if stage == 'second':
        data = read(SECOND_FIXTURE)
        verify_second(data)
        controls = second_negative_controls(data)
        recipes = ('mac-apple', 'mac-portable') if target == 'mac-metal' else ('chrome',)
        for recipe in recipes:
            for scene in ROUTES:
                row = data['rows'][f'{recipe}/{scene}']
                reuse = [row[f'{number}-candidate-detailed']['summary']['executions'][HORIZON]
                         for number in (1, 2)]
                print(f'{recipe}/{scene} candidate horizon executed/skipped by round: '
                      f'{[(entry["executed"], entry["skipped"]) for entry in reuse]}')
                for name, entry in row['comparison'].items():
                    if 'p50_delta_by_round' in entry:
                        print(f'{recipe}/{scene} {name} ({entry["arm"]}): candidate-parent p50 '
                              f'{entry["p50_delta_by_round"]} p95 {entry["p95_delta_by_round"]} ms, '
                              f'parent repeat spread p50 {entry["p50_parent_repeat_spread"]} ms')
        print(f'PASS: {target} {len(recipes) * 2} rows, parent and candidate complete routes in alternating '
              f'order, the parent drawing the horizon layer in every batch, the candidate reporting each '
              f'batch drawn or kept, and {controls} rejection controls')
        return
    if stage != 'baseline':
        raise ValueError(f'No verified {stage} cost comparison is available')
    data = read(FIXTURE)
    verify(data)
    negative_controls(data)
    rows = 4 if target == 'mac-metal' else 2
    print(f'PASS: {target} {rows} capture-off baseline rows, paired repeat controls, '
          'source execution states and seven rejection controls')


def check_horizon_decision(target):
    decision = read(HORIZON_DECISION_FIXTURE)
    require(decision['disposition'] == 'redraw', 'The shipping disposition must restore redraw')
    build = decision['build']
    require(not build['dirty'] and build['built_by_this_run'] and re.fullmatch(r'[0-9a-f]{40}', build['commit'])
            and all(re.fullmatch(r'[0-9a-f]{64}', build[key]) for key in ('v1_game_sha256', 'wasm_sha256')),
            'Missing shipping build identity')
    require(set(decision['rows']) == {f'{recipe}/{scene}' for recipe, scene in ROWS},
            'Missing or extra shipping route')
    configs = showcase.exit_rows()
    for recipe, scene in ROWS:
        if (target == 'chrome-webgpu') != (recipe == 'chrome'):
            continue
        name = f'{recipe}/{scene}'
        row = decision['rows'][name]
        require(row['credited_saving_ms'] == 0, f'{name}: dropped trial received recovery credit')
        arm = 'detailed' if recipe == 'mac-portable' else 'fixed'
        key = 'wasm_sha256' if recipe == 'chrome' else 'v1_game_sha256'
        require(row['artifact_sha256'] == build[key], f'{name}: route used another artifact')
        check_arm(row, recipe, scene, arm, build, configs[recipe]['expect'])
        # One state pair per completed batch, grouped by the horizon producer and its air reader.
        batches = row['timed_execution_states']
        require(batches == [{'horizon': 'drawn', 'air': 'drawn', 'count': row['batch_count']}]
                and row['batch_count'] == row['meta']['detailed_records'],
                f'{name}: the horizon or its air reader skipped or lacked execution evidence')
        require(all(all(sample['source_passes_ns'].get(pass_name) is not None
                        for pass_name in (HORIZON, AIR_HEIGHTS)) for sample in row['samples']),
                f'{name}: sample contradicts the redraw record')
        print(f'{name}: {row["batch_count"]} timed redraws, zero skips, 0 ms credited')
    if target == 'mac-metal':
        witnesses = decision['mac_sun_maps']
        require(set(witnesses) == {'AppleTile', 'Portable'}, 'Missing Mac Sun map witness recipe')
        for recipe, slots in witnesses.items():
            require([slot['index'] for slot in slots] == [0, 1]
                    and slots[0]['submission'] < slots[1]['submission'],
                    f'{recipe}: missing distinct in-flight submissions')
            for slot in slots:
                width, height, layers = slot['extent']
                require(slot['format'] == 'Depth32Float' and [width, height, layers] == [2048, 2048, 20],
                        f'{recipe}: incompatible Sun map receipt')
                textures, other_bytes = slot['shadow_off']
                expected = [textures + 1, other_bytes + width * height * layers * 4]
                require(slot['storage_report'] == slot['frame_extent'] == expected,
                        f'{recipe}: submitted Sun map must count once in each report')
            print(f'{recipe}: two in-flight readable Sun maps, each counted once in both reports')
    print(f'PASS: {target} restored horizon redraw on both routes')


def route_summary(receipt, samples):
    """Whole-route measures of one take, from every retained submission."""
    coverage = receipt['coverage']
    summary = {'present interval': receipt['present_intervals']['ms'],
               'callback interval': receipt['callbacks']['ms'],
               'cpu_ms': receipt['cpu_ms']}
    if samples:
        removed = [sum(sample['source_passes_ns'].get(name) or 0 for name in REMOVED_OUTLINES) / 1e6
                   for sample in samples if sample['source_passes_ns'] is not None]
        summary.update({
            'removed outline work': distribution(removed),
            'GPU span': coverage['gpu_span_ms'],
            'feature_ms': coverage['feature_ms'],
            'executions': {name: {key: entry[key] for key in ('executed', 'timed', 'unmeasured', 'skipped', 'absent')}
                           for name, entry in coverage['pass'].items()},
            'batches': coverage['batches_in_samples'],
            'missing_batches': coverage['missing_batches_in_samples'],
            'unmeasured_group': coverage['unmeasured_group'],
        })
    return summary


def measure(summary, name):
    if name == 'removed outline work' or name == 'GPU span' or name == 'present interval':
        return summary.get(name)
    if name == 'scene encode and submit':
        return summary['cpu_ms'].get(name) or summary['cpu_ms'].get('surface encode and submit')
    return summary.get('feature_ms', {}).get(name)


def comparison(row):
    """Parent and candidate per round, with the repeat spread of each build."""
    result = {}
    for name in COMPARED:
        arm = 'control' if name == 'present interval' else 'detailed'
        entry = {}
        for build in BUILDS:
            values = [measure(row[f'{number}-{build}-{arm}']['summary'], name) for number in (1, 2)]
            entry[build] = [{'p50': value['p50'], 'p95': value['p95']} if value and value['n'] else None
                            for value in values]
        if all(value is not None for build in BUILDS for value in entry[build]):
            for statistic in ('p50', 'p95'):
                parent = [value[statistic] for value in entry['parent']]
                candidate = [value[statistic] for value in entry['candidate']]
                entry[f'{statistic}_delta_by_round'] = [round(c - q, 6) for c, q in zip(candidate, parent)]
                entry[f'{statistic}_parent_repeat_spread'] = round(max(parent) - min(parent), 6)
        entry['arm'] = arm
        result[name] = entry
    return result


def first_account(session, fixture):
    identity = read(session / 'session.json')
    compiled = {'session': session.name, 'identity': identity, 'rows': {}}
    compact = {'stage': 'first', 'session': session.name, 'builds': identity['builds'],
               'removed_passes': sorted(REMOVED_OUTLINES), 'kept_outlines': sorted(KEPT_OUTLINES),
               'unaffected_rows': {},
               'affected_scope': 'SUN_OUTLINE_RADIUS in thrum-render shader_constants.rs sets the outline count '
                                 'for every recipe and both routes, so all six rows are affected.',
               'rows': {}}
    for recipe, scene in ROWS:
        row = f'{recipe}/{scene}'
        takes, reduced = {}, {}
        for number, build, arm in PAIR_ARMS:
            key = f'{number}-{build}-{arm}'
            record, samples = take(session / f'{number}-{recipe}-{scene}-{build}-{arm}', recipe, scene, arm)
            record['summary'] = route_summary(record, samples)
            takes[key] = record
            reduced[key] = token(record, samples) | {'summary': record['summary']}
        compact['rows'][row] = reduced
        compiled['rows'][row] = takes
        compact['rows'][row]['comparison'] = comparison(reduced)
        compiled['rows'][row]['comparison'] = compact['rows'][row]['comparison']
    verify_first(compact)
    showcase.write_json(session / 'account.json', compiled)
    fixture.parent.mkdir(parents=True, exist_ok=True)
    showcase.write_json(fixture, compact)


def verify_first(data):
    require(data['stage'] == 'first' and bool(data['session']) and
            set(data['rows']) == {f'{recipe}/{scene}' for recipe, scene in ROWS} and not data['unaffected_rows'],
            'Missing or extra trial row')
    require(set(data['removed_passes']) == REMOVED_OUTLINES and set(data['kept_outlines']) == KEPT_OUTLINES,
            'The trial names other passes')
    builds = data['builds']
    require(set(builds) == set(BUILDS), 'Missing parent or candidate build')
    for label in BUILDS:
        found = builds[label]
        require(found['dirty'] is False and found['built_by_this_run'] is True and
                re.fullmatch(r'[0-9a-f]{40}', found['commit']) and
                all(re.fullmatch(r'[0-9a-f]{64}', found[key]) for key in ('wasm_sha256', 'v1_game_sha256')),
                f'Invalid {label} build identity')
    require(builds['parent']['commit'] != builds['candidate']['commit'] and
            builds['parent']['v1_game_sha256'] != builds['candidate']['v1_game_sha256'] and
            builds['parent']['wasm_sha256'] != builds['candidate']['wasm_sha256'],
            'Parent and candidate are the same build')
    configs = showcase.exit_rows()
    for recipe, scene in ROWS:
        row = data['rows'][f'{recipe}/{scene}']
        require(set(row) == {f'{n}-{b}-{a}' for n, b, a in PAIR_ARMS} | {'comparison'},
                f'{recipe}/{scene}: missing or extra trial arm')
        digests = set()
        for number, build, arm in PAIR_ARMS:
            run = row[f'{number}-{build}-{arm}']
            entry = f'{recipe}/{scene}/{number}-{build}-{arm}'
            check_arm(run, recipe, scene, arm, builds[build], configs[recipe]['expect'])
            digests.add(run['meta']['registry_digest'])
            summary = run['summary']
            require(summary['present interval'] == run['present_intervals']['ms'],
                    f'{entry}: summary cadence differs from the take')
            if arm != 'detailed':
                continue
            executions = summary['executions']
            batches = summary['batches']
            require(batches > 0, f'{entry}: no timed batches')
            for name in KEPT_OUTLINES:
                require(executions.get(name, {}).get('executed') == batches,
                        f'{entry}: a 4 m or 8 m outline did not draw in every batch')
            removed = [executions.get(name, {}).get('executed', 0) for name in REMOVED_OUTLINES]
            if build == 'parent':
                require(removed == [batches] * 3, f'{entry}: the parent skipped a 16 m outline')
            else:
                require(removed == [0] * 3 and summary['removed outline work']['p95'] == 0,
                        f'{entry}: the candidate drew a 16 m outline')
            for sample in run['samples']:
                drawn = REMOVED_OUTLINES & set(sample['source_passes_ns'])
                require(drawn == (REMOVED_OUTLINES if build == 'parent' else set()),
                        f'{entry}: a retained submission contradicts the trial')
        require(len(digests) == 1, f'{recipe}/{scene}: registry digest changed between arms')
        require(row['comparison'] == comparison(row), f'{recipe}/{scene}: comparison does not match its takes')
    verify_pair_order(data)


def first_negative_controls(data):
    variants = []
    missing = deepcopy(data)
    del missing['rows']['mac-apple/exit']
    variants.append(('missing row', missing))
    same = deepcopy(data)
    same['builds']['candidate'] = same['builds']['parent']
    variants.append(('same build on both arms', same))
    drawn = deepcopy(data)
    run = drawn['rows']['mac-apple/valley']['1-candidate-detailed']
    run['summary']['executions']['synthetic Sun cascade 2 outline 1'] = {
        'executed': run['summary']['batches'], 'timed': run['summary']['batches'],
        'unmeasured': 0, 'skipped': 0, 'absent': 0}
    variants.append(('candidate draws a removed outline', drawn))
    kept = deepcopy(data)
    del kept['rows']['chrome/exit']['2-candidate-detailed']['summary']['executions']['synthetic Sun cascade 1 outline 3']
    variants.append(('candidate drops an 8 m outline', kept))
    order = deepcopy(data)
    row = order['rows']['mac-portable/exit']
    row['1-parent-detailed']['meta'], row['1-candidate-detailed']['meta'] = (
        row['1-candidate-detailed']['meta'], row['1-parent-detailed']['meta'])
    variants.append(('arms out of alternating order', order))
    forged = deepcopy(data)
    forged['rows']['mac-apple/exit']['comparison']['GPU span']['candidate'][0]['p50'] -= 1
    variants.append(('comparison differs from its takes', forged))
    unaffected = deepcopy(data)
    unaffected['unaffected_rows']['chrome/valley'] = 'claimed'
    variants.append(('unsupported unaffected row', unaffected))
    for name, malformed in variants:
        try:
            verify_first(malformed)
        except (ValueError, KeyError):
            continue
        raise ValueError(f'Negative control accepted: {name}')
    return len(variants)


def second_summary(receipt, samples):
    """Whole-route measures of one WP3 take. A kept horizon layer counts as zero work."""
    coverage = receipt['coverage']
    summary = {'present interval': receipt['present_intervals']['ms'],
               'callback interval': receipt['callbacks']['ms'],
               'cpu_ms': receipt['cpu_ms']}
    if samples:
        timed = [sample for sample in samples if sample['source_passes_ns'] is not None]
        summary.update({
            'horizon heights': distribution((sample['source_passes_ns'].get(HORIZON) or 0) / 1e6
                                            for sample in timed),
            'air shadow heights': distribution((sample['source_passes_ns'].get(AIR_HEIGHTS) or 0) / 1e6
                                               for sample in timed),
            'GPU span': coverage['gpu_span_ms'],
            'feature_ms': coverage['feature_ms'],
            'executions': {name: {key: entry[key] for key in ('executed', 'timed', 'unmeasured', 'skipped', 'absent')}
                           for name, entry in coverage['pass'].items()},
            'batches': coverage['batches_in_samples'],
            'missing_batches': coverage['missing_batches_in_samples'],
            'unmeasured_group': coverage['unmeasured_group'],
        })
    return summary


def second_measure(summary, name):
    if name in ('horizon heights', 'air shadow heights', 'GPU span', 'present interval'):
        return summary.get(name)
    if name == 'scene encode and submit':
        return summary['cpu_ms'].get(name) or summary['cpu_ms'].get('surface encode and submit')
    if name == 'mapping and upload':
        return summary['cpu_ms'].get(name)
    return summary.get('feature_ms', {}).get(name)


def second_comparison(row):
    """Parent and candidate per round, with the repeat spread of each build."""
    result = {}
    for name in SECOND_COMPARED:
        arm = 'control' if name == 'present interval' else 'detailed'
        entry = {}
        for build in BUILDS:
            values = [second_measure(row[f'{number}-{build}-{arm}']['summary'], name) for number in (1, 2)]
            entry[build] = [{'p50': value['p50'], 'p95': value['p95']} if value and value['n'] else None
                            for value in values]
        if all(value is not None for build in BUILDS for value in entry[build]):
            for statistic in ('p50', 'p95'):
                parent = [value[statistic] for value in entry['parent']]
                candidate = [value[statistic] for value in entry['candidate']]
                entry[f'{statistic}_delta_by_round'] = [round(c - q, 6) for c, q in zip(candidate, parent)]
                entry[f'{statistic}_parent_repeat_spread'] = round(max(parent) - min(parent), 6)
        entry['arm'] = arm
        result[name] = entry
    return result


SECOND_SCOPE = ('The horizon height layer and its retention are recipe-independent thrum-render code, so all six '
                'rows are affected. On the valley the grounded movers change the drawn rows every tick, so the '
                'candidate keeps few or no layers there; the exit moves only aloft balloons.')


def second_account(session, fixture):
    identity = read(session / 'session.json')
    compiled = {'session': session.name, 'identity': identity, 'rows': {}}
    compact = {'stage': 'second', 'session': session.name, 'builds': identity['builds'],
               'trial_pass': HORIZON, 'consumer_pass': AIR_HEIGHTS, 'unaffected_rows': {},
               'affected_scope': SECOND_SCOPE, 'rows': {}}
    for recipe, scene in ROWS:
        row = f'{recipe}/{scene}'
        takes, reduced = {}, {}
        for number, build, arm in PAIR_ARMS:
            key = f'{number}-{build}-{arm}'
            record, samples = take(session / f'{number}-{recipe}-{scene}-{build}-{arm}', recipe, scene, arm)
            record['summary'] = second_summary(record, samples)
            takes[key] = record
            reduced[key] = token(record, samples) | {'summary': record['summary']}
        compact['rows'][row] = reduced
        compiled['rows'][row] = takes
        compact['rows'][row]['comparison'] = second_comparison(reduced)
        compiled['rows'][row]['comparison'] = compact['rows'][row]['comparison']
    verify_second(compact)
    showcase.write_json(session / 'account.json', compiled)
    fixture.parent.mkdir(parents=True, exist_ok=True)
    showcase.write_json(fixture, compact)


def verify_pair_order(data):
    earlier_end = None
    for number, order, builds_order, arms in (
            (1, ROWS, BUILDS, ('detailed', 'control')),
            (2, list(reversed(ROWS)), tuple(reversed(BUILDS)), ('control', 'detailed'))):
        for recipe, scene in order:
            for arm in arms:
                for build in builds_order:
                    meta = data['rows'][f'{recipe}/{scene}'][f'{number}-{build}-{arm}']['meta']
                    start, end = (datetime.fromisoformat(meta[key]) for key in ('observed_start', 'observed_end'))
                    require(start < end and (earlier_end is None or earlier_end <= start),
                            'Takes overlapped or departed from the alternating, reversed comparison')
                    earlier_end = end


def verify_second(data):
    require(data['stage'] == 'second' and bool(data['session']) and
            set(data['rows']) == {f'{recipe}/{scene}' for recipe, scene in ROWS} and not data['unaffected_rows'],
            'Missing or extra trial row')
    require(data['trial_pass'] == HORIZON and data['consumer_pass'] == AIR_HEIGHTS, 'The trial names other passes')
    builds = data['builds']
    require(set(builds) == set(BUILDS), 'Missing parent or candidate build')
    for label in BUILDS:
        found = builds[label]
        require(found['dirty'] is False and found['built_by_this_run'] is True and
                re.fullmatch(r'[0-9a-f]{40}', found['commit']) and
                all(re.fullmatch(r'[0-9a-f]{64}', found[key]) for key in ('wasm_sha256', 'v1_game_sha256')),
                f'Invalid {label} build identity')
    require(builds['parent']['commit'] != builds['candidate']['commit'] and
            builds['parent']['v1_game_sha256'] != builds['candidate']['v1_game_sha256'] and
            builds['parent']['wasm_sha256'] != builds['candidate']['wasm_sha256'],
            'Parent and candidate are the same build')
    configs = showcase.exit_rows()
    for recipe, scene in ROWS:
        row = data['rows'][f'{recipe}/{scene}']
        require(set(row) == {f'{n}-{b}-{a}' for n, b, a in PAIR_ARMS} | {'comparison'},
                f'{recipe}/{scene}: missing or extra trial arm')
        digests = set()
        for number, build, arm in PAIR_ARMS:
            run = row[f'{number}-{build}-{arm}']
            entry = f'{recipe}/{scene}/{number}-{build}-{arm}'
            check_arm(run, recipe, scene, arm, builds[build], configs[recipe]['expect'])
            digests.add(run['meta']['registry_digest'])
            summary = run['summary']
            require(summary['present interval'] == run['present_intervals']['ms'],
                    f'{entry}: summary cadence differs from the take')
            if arm != 'detailed':
                continue
            batches = summary['batches']
            require(batches > 0, f'{entry}: no timed batches')
            horizon = summary['executions'].get(HORIZON, {})
            require(horizon.get('absent') == 0 and horizon.get('unmeasured') == 0 and
                    summary['executions'].get(AIR_HEIGHTS, {}).get('executed') == batches,
                    f'{entry}: the horizon layer or its air shadow reader lacks a state in a batch')
            if build == 'parent':
                require(horizon['executed'] == batches and horizon['skipped'] == 0,
                        f'{entry}: the parent kept a horizon layer')
            else:
                require(horizon['executed'] + horizon['skipped'] == batches and horizon['executed'] > 0,
                        f'{entry}: the candidate never drew its horizon layer')
                if scene == 'exit':
                    require(horizon['skipped'] > horizon['executed'],
                            f'{entry}: the candidate kept too few exit horizon layers')
            for sample in run['samples']:
                drawn = HORIZON in sample['source_passes_ns']
                kept = HORIZON in sample['source_skips']
                require(drawn != kept and (drawn or build == 'candidate'),
                        f'{entry}: a retained submission contradicts the trial')
        require(len(digests) == 1, f'{recipe}/{scene}: registry digest changed between arms')
        require(row['comparison'] == second_comparison(row), f'{recipe}/{scene}: comparison does not match its takes')
    verify_pair_order(data)


def second_negative_controls(data):
    variants = []
    missing = deepcopy(data)
    del missing['rows']['mac-apple/exit']
    variants.append(('missing row', missing))
    same = deepcopy(data)
    same['builds']['candidate'] = same['builds']['parent']
    variants.append(('same build on both arms', same))
    kept = deepcopy(data)
    run = kept['rows']['mac-portable/exit']['1-parent-detailed']['summary']['executions'][HORIZON]
    run['executed'] -= 1
    run['timed'] -= 1
    run['skipped'] += 1
    variants.append(('parent keeps a horizon layer', kept))
    dropped = deepcopy(data)
    run = dropped['rows']['chrome/exit']['2-candidate-detailed']['summary']['executions'][HORIZON]
    run['skipped'] -= 1
    run['absent'] += 1
    variants.append(('candidate drops a horizon layer without a skip', dropped))
    never = deepcopy(data)
    run = never['rows']['mac-apple/exit']['1-candidate-detailed']['summary']
    run['executions'][HORIZON] = {'executed': 0, 'timed': 0, 'unmeasured': 0,
                                  'skipped': run['batches'], 'absent': 0}
    variants.append(('candidate never draws its layer', never))
    order = deepcopy(data)
    row = order['rows']['mac-portable/valley']
    row['1-parent-detailed']['meta'], row['1-candidate-detailed']['meta'] = (
        row['1-candidate-detailed']['meta'], row['1-parent-detailed']['meta'])
    variants.append(('arms out of alternating order', order))
    forged = deepcopy(data)
    forged['rows']['mac-apple/exit']['comparison']['GPU span']['candidate'][0]['p50'] -= 1
    variants.append(('comparison differs from its takes', forged))
    unaffected = deepcopy(data)
    unaffected['unaffected_rows']['chrome/valley'] = 'claimed'
    variants.append(('unsupported unaffected row', unaffected))
    for name, malformed in variants:
        try:
            verify_second(malformed)
        except (ValueError, KeyError):
            continue
        raise ValueError(f'Negative control accepted: {name}')
    return len(variants)


def diagnostic_account(session, *, legacy_atmosphere=False):
    identity = read(session / 'session.json')
    rows = {}
    for folder in sorted(path for path in session.iterdir() if (path / 'launch.json').is_file()):
        launch = read(folder / 'launch.json')
        receipt, samples = take(folder, launch['row'], launch['route'], 'fixed',
                                held=launch['held_pose'], legacy_atmosphere=legacy_atmosphere)
        require(all(extent == (1158, 749) and tier == 2
                    for extent, tier in (bucket['value'] for bucket in receipt['workload'])),
                f'{folder.name}: fixed-workload diagnostic selected another extent or tier')
        require(all(sample['extent'] == [1158, 749] and sample['tier'] == 2 for sample in samples),
                f'{folder.name}: fixed-workload diagnostic submitted another extent or tier')
        receipt['meta']['artifact_sha256'] = launch['artifact_sha256']
        rows[folder.name] = receipt
    require(rows, 'No fixed-workload diagnostic receipts')
    showcase.write_json(session / 'account.json', {'identity': identity, 'rows': rows})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('session', type=Path, nargs='?')
    parser.add_argument('--legacy-atmosphere', action='store_true',
                        help='recover cached graph stages for the retained WP1 release receipts')
    parser.add_argument('--target', choices=['mac-metal', 'chrome-webgpu'])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument('--check-cost', choices=['frame-headroom', 'integrated', 'baseline', 'first', 'repair',
                                               'horizon-decision', 'residual', 'full-refresh-candidate'])
    mode.add_argument('--fixture', type=Path)
    mode.add_argument('--diagnostic', action='store_true')
    mode.add_argument('--first', type=Path, metavar='FIXTURE', help='account for a WP2 parent and candidate session')
    mode.add_argument('--second', type=Path, metavar='FIXTURE', help='account for a WP3 parent and candidate session')
    args = parser.parse_args()
    if args.check_cost:
        if not args.target:
            parser.error('--check-cost requires --target')
        check(args.check_cost, args.target)
        return
    if args.session is None:
        parser.error('session path is required')
    if args.first:
        first_account(args.session, args.first)
    elif args.second:
        second_account(args.session, args.second)
    elif args.diagnostic:
        diagnostic_account(args.session, legacy_atmosphere=args.legacy_atmosphere)
    else:
        account(args.session, args.fixture, legacy_atmosphere=args.legacy_atmosphere)


if __name__ == '__main__':
    main()
