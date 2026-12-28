"""Short fixed-clock reviews using the same two image taps as the weather battery."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

from capture_weather import ROOT, record, walk_controls
import player_routes
import player_sdk
import river_bend
from weather_battery import checked_take, check_submissions, read
from weather_review import light_changes

# Each additional scene should exercise something the others cannot reveal.
# The clock in the player is always playback seconds, including the time lapse.
CLASSIC = [
    ('crossing', 'Across the mist', 'crossing.pair.broken', 16, 1,
     'Follow both sterns through the turn. Watch the wake meet the second boat, the air and the reflection.'),
    ('strand', 'Along the beach', 'walk.sea', 9, 1,
     'Trace one crest from the swell through collapse. Follow the leading edge and the retreat around the rocks.'),
    ('reef', 'Inside the break', 'walk.reef.across', 9, 1,
     'Follow the lip overhead and the exit. Check visibility through spray, the face and the moving waterline.'),
    ('river', 'Wade the Alder', 'walk.river.across.low', 18, 1,
     'Wade from bank to bank through the flood. Look at foot contact, submerged stones, the waterline and the far bank.'),
    ('storm', 'The front arrives', 'squall.at780', 16, 60,
     'Watch distant rain, nearby water, moving shadows, vegetation and adaptation as the light changes.'),
    ('sunset', 'Last light', 'clear.solar.at1560', 22, 60,
     'Watch direct light leave the hillside at sunset. Follow the reflection, the exposure change and the tree silhouettes.'),
]
TARGETS = ('metal', 'chrome')
WATER = [
    ('swell', 'Down to the whitecaps', 'player.swell', 8, 1,
     'Descend to the wave tops at low sun. Track crest direction, foam lifetime and glitter.'),
    ('buoys', 'Beam on', 'player.buoys', 7, 1,
     'Watch the hull and the buoys roll, ride over the swell and settle into the troughs.'),
    ('turn', 'Cut the engine', 'player.turn', 10, 1,
     'Follow both arms of the wake through acceleration, a hard turn and a stop.'),
    ('crossing', 'Across the wake', 'player.crossing', 9, 1,
     'Watch a launch cross the bow. Follow the rolling crests past the buoys and under the second hull.'),
    player_routes._scenes['launch'],
    ('strand', 'The strand', 'player.strand', 9, 1, CLASSIC[1][-1]),
    player_routes._scenes['break'],
    ('dive', 'Deep water', 'player.dive', 12, 1,
     'Follow the moving waterline both ways. Look up at the Sun and down through thirteen metres of water.'),
    ('shallows', 'From the bed', 'player.shallows', 7, 1,
     'Follow caustics over the bed and look back up through the window in the surface.'),
    ('fall', 'Over the lip', 'player.fall', 7, 1,
     'Follow an airborne sheet into the plunge pool. Watch spray, aeration and the current below.'),
    ('surge', 'The spring rises', 'player.surge', 9, 1,
     'Watch the rivulets join as discharge rises. Follow the return of the current at the pool and the wet edge.'),
    ('brink', 'The last reach', 'player.brink', 7, 1,
     'Rise from the side of the fall. Follow the thinning stream across the bed to the rock shelf.'),
    ('ledge', 'Over the boulders', 'player.ledge', 8, 1,
     'Follow a trickle onto the ledges. Watch the split, spray, and the wet rock as the flow retreats.'),
    ('plume', 'Under the spray', 'player.plume', 7, 1,
     'Walk along the pool. Check the changing silhouette, light through spray and contact with the rocks.'),
    ('rapids', 'Riffles', 'player.rapids', 9, 1,
     'Follow the fast current over the gravel into slow water. Watch where foam forms and disperses.'),
    ('gorge', 'In the gorge', 'player.gorge', 11, 1,
     'Crouch at the bank and watch the current divide at rocks and rejoin over the rough bed.'),
    ('split', 'Across the shoal', 'player.split', 12, 1,
     'Follow the gorge across its shallow shelf. Watch the current split at rocks and rejoin downstream.'),
    player_routes._scenes['ford'],
    ('mirror', 'Low sun on the lake', 'player.mirror', 7, 1,
     'Follow the reflection of the far bank through the pan. Watch the shore and floating objects.'),
    ('passage', 'A launch on the lake', 'player.passage', 7, 1,
     'Repeat the pan with a driven boat. Follow the hull in the mirror and the shore reflection across its wake.'),
    ('departure', 'From rest to cruising speed', 'player.departure', 10, 1,
     'Watch the trim change as the boat picks up speed. Follow the wash astern and the crests that outlive the thrust.'),
    ('sill', 'Across the sill', 'player.sill', 8, 1,
     'Watch the lake spill over the ridge at 90× lake time. Follow the flow back and check the water left behind.'),
    ('spill', 'At the crossing', 'player.spill', 8, 1,
     'Watch the same flood from the bank. Check the stream where it meets the two pools and the reflected trees.'),
    ('ballast', 'Four ballast loads', 'player.ballast', 10, 1,
     'Watch four identical boxes fall. Three float at different depths and one sinks. Follow their waves and reflections.'),
    ('skip', 'Throw a stone', 'player.skip', 6, 1,
     'Compare a heavy vertical entry with a flat skipping throw and watch the first rings expand.'),
    ('jet', 'The returning jet', 'player.jet', 4, 1,
     'Follow the hollow inside the crown, the rising column, the leading drop and the return to the lake.'),
    ('subentry', 'Under the impact', 'player.subentry', 5, 1,
     'Watch the same entry from the lake bed. Follow the air cavity, the shadow and the stone coming to rest.'),
    ('descent', 'Below the shallow shelf', 'player.descent', 9, 1,
     'Follow the pocket down in two metres of water. Watch the neck close and the last bubbles rise after impact.'),
    ('glance', 'Along the contact', 'player.glance', 4, 1,
     'Look along the surface. Follow the moving depression and the two thin sheets that lift beside it.'),
    ('skipping', 'Across a still lake', 'player.skipping', 12, 1,
     'Track the flat stone and watch the rings from the last three bounces cross and spread apart.'),
    ('interference', 'Crossing ripples', 'player.interference', 12, 1,
     'Repeat the throw into the outgoing wave from the heavy drop. Compare the bounces and crossings.'),
    ('hold', 'Taking water', 'player.hold', 11, 1,
     'Watch water enter through three holes. Check flooding, freeboard and the hull settling on the bed.'),
    ('barrel', 'Pierce the barrel', 'player.barrel', 10, 1,
     'Watch the tap close, the last water arrive, and the draining jet fall short as the pressure drops.'),
    ('cup', 'Drips on the pier', 'player.cup', 5, 1,
     'Follow drops into a cup. Look for an off-centre disturbance, reflection at the walls and damping.'),
    player_routes._scenes['yard'],
    ('rings', 'After the rain', 'player.rings', 7, 1,
     'Watch two impacts in one shallow hollow. Follow the rings through each other and back from the sill.'),
    ('ripples', 'At water level', 'player.ripples', 7, 1,
     'Watch the same two strikes from the far side. Follow the reflection and the floating marker through the waves.'),
    ('tread', 'Across the paving', 'player.tread', 9, 1,
     'Follow each step from the side. Check the first splash, the next trough and the quiet water left behind.'),
    ('ice', 'First ice', 'sdk.ice', 6, 1,
     'Follow the freezing edge from the sheltered pier into flowing water.'),
    ('thaw', 'A change of season', 'sdk.thaw', 20, 1,
     'Watch the same valley through rain, lightning, a freeze, thaw and recovery on the accelerated weather clock.'),
]
RELEASE = [('bend', 'River Bend', river_bend.PASSAGE, river_bend.DURATION, 1,
            'Follow the gravel bar between the channels and climb into the trees as the sun catches the shallows.')]
SUITES = {'water': WATER, 'player': RELEASE + player_routes.SHOTS, 'transition': RELEASE + player_routes.TRANSITION,
          'engine': player_routes.SHOTS,
          'original': player_routes.ORIGINAL, 'classic': CLASSIC}


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def schedule(suite='player'):
    return [dict(id=key, title=title, passage=route, seconds=seconds, rate=rate, look=look)
            for key, title, route, seconds, rate, look in SUITES[suite]]


def inspect(directory, job, commit):
    track = job.passage in player_routes.ROUTES
    sdk = job.passage in player_sdk.GAMES
    bend = job.passage == river_bend.PASSAGE
    front = not (bend or sdk or track or job.passage.startswith('walk.'))
    take, data = checked_take(directory, job, commit, front=front)
    if bend:
        river_bend.check(data, job, commit)
        return take
    if sdk:
        player_sdk.check(data, job, commit)
        return take
    check_submissions(take, data, front=front)
    if track:
        expected = player_routes.replay(job) | {'commit': commit}
        if data.get('replay') != expected or data['extent'] != expected['extent']:
            raise ValueError(f'wrong scene input track in {directory}')
        if job.target == 'metal':
            if data['target'] != 'mac-metal' or data['game'] != expected['game']:
                raise ValueError(f'wrong Metal scene in {directory}')
        elif (data['target'] != 'chrome-webgpu' or not data['passed'] or data['commit'] != commit
              or data['route'] != expected['route']
              or data['command'] != f"./dev scene tests/{expected['example']} --web"):
            raise ValueError(f'wrong browser scene in {directory}')
        return take
    if not front and data.get('walk_edits') != walk_controls(job.passage):
        raise ValueError(f'wrong shore controls in {directory}')
    if data['commit'] != commit or data['extent'] != take['extent']:
        raise ValueError(f'wrong submitted revision or extent in {directory}')
    if job.target == 'metal':
        if (data['passage'] != job.passage or data['target'] != 'mac-metal'
                or data['launch_quality'] != job.quality):
            raise ValueError(f'wrong Metal source in {directory}')
    else:
        query = ('?passage=' + job.passage + '&quality=' + job.quality + '&observe=weather' if front
                 else '?walk=' + job.passage.split('.')[1] + '&quality=' + job.quality)
        if data['route'] != query or data['target'] != 'chrome-webgpu' or not data['passed']:
            raise ValueError(f'wrong Chrome source in {directory}')
    if job.passage == 'squall.at780':
        rain = [f['clouds']['eye_rain'] for f in data['frames']]
        if not (rain[0] == rain[-1] == 0 and max(rain) > 0):
            raise ValueError('the front must bring rain to the observer and clear')
    if job.passage == 'crossing.pair.broken':
        if not any(f['clouds']['air_wakes'] for f in data['frames']):
            raise ValueError('the launches did not stir the mist')
    if job.passage == 'tower.pair.at1450':
        if not all(f['clouds']['eye_rain'] > 0 for f in data['frames']):
            raise ValueError('the shower must reach the launch throughout the crossing')
    if job.passage == 'hollow.broken.walk.at47736':
        if not any(f['clouds'].get('ground_peak', 0) > 0 for f in data['frames']):
            raise ValueError('no fog in the hollow')
    return take


def capture(args):
    commit = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip()
    if subprocess.check_output(['git', 'status', '--porcelain'], cwd=ROOT):
        raise ValueError('record from a clean commit so the round can be repeated')
    for shot in schedule(args.suite):
        output = args.output / shot['id'] / args.target
        job = argparse.Namespace(target=args.target, quality=args.quality, full=args.full,
                                 seconds=shot['seconds'], fps=30, passage=shot['passage'], off=False)
        if not output.exists():
            output.parent.mkdir(exist_ok=True, parents=True)
            # Publish only a complete take. A failed visit can restart at this scene.
            with tempfile.TemporaryDirectory(dir=output.parent) as temp:
                job.output = Path(temp) / 'recording'
                record(job)
                inspect(job.output, job, commit)
                job.output.rename(output)
        else:
            inspect(output, job, commit)
        print(f"Verified {shot['id']} on {args.target}", flush=True)


def sheet(movie, count):
    # A navigation aid only. Reviewers must see the actual motion.
    image = movie.with_name('strip.jpg')
    step = (count - 1) // 6
    subprocess.run(['ffmpeg', '-v', 'error', '-nostdin', '-y', '-i', str(movie),
                    '-vf', f"select='not(mod(n-{step//2},{step}))',scale=320:180,tile=3x2",
                    '-frames:v', '1', '-q:v', '3', str(image)], check=True)


def assemble(root, suite='player'):
    shots = schedule(suite)
    first = read(root / shots[0]['id'] / 'metal/take.json')
    commit = first['commit']
    for shot in shots:
        shot['views'] = {}
        pair = []
        for target in TARGETS:
            directory = root / shot['id'] / target
            job = argparse.Namespace(target=target, quality=first['quality'], full=first['extent']==[2560,1440],
                                     seconds=shot['seconds'], fps=30, passage=shot['passage'])
            take = inspect(directory, job, commit)
            if shot['passage'] in player_routes.ROUTES:
                shot['controls'] = digest(player_routes.replay(job))
            if shot['passage'] == river_bend.PASSAGE:
                data = read(directory / take['submissions'])
                shot['release'] = True
                shot['project'] = data['project']
                shot['controls'] = digest([river_bend.replay(job), data['project']])
                pair.append(data)
            if shot['passage'] in player_sdk.GAMES:
                replay = player_sdk.replay(job)
                shot['controls'] = digest(replay)
                shot['source_hz'] = replay['hz']
                pair.append(read(directory / take['submissions']))
            movie = directory / 'weather.mp4'
            luma, delta = light_changes(movie, take['frames'])
            if min(luma) <= 16 or max(luma) >= 235 or not max(delta):
                raise ValueError(f'check black, clipped or frozen sequence in {movie}')
            sheet(movie, take['frames'])
            shot['views'][target] = dict(movie=movie.relative_to(root).as_posix(), sha256=take['sha256'],
                                         largest_change_tick=delta.index(max(delta))*take['step'])
        if shot['passage'] == river_bend.PASSAGE:
            river_bend.compare(*pair)
        elif pair:
            player_sdk.compare(*pair)
    data = dict(commit=commit, quality=first['quality'], extent=first['extent'], fps=30, shots=shots)
    if suite != 'classic':
        data['suite'] = suite
    data['round'] = digest(data)
    return data


def comparison(data, previous, root):
    old = read(previous / 'round.json')
    def routes(run):
        return {s['id']: (s['passage'], s['rate'], s['seconds'], s.get('controls')) for s in run['shots']}
    # A wider round can reorder, retire or add journeys. A reused ID must
    # identify the same passage and control track, even for an optional control.
    before, after = routes(old), routes(data)
    common = before.keys() & after.keys()
    if (not common or len(before) != len(old['shots']) or len(after) != len(data['shots'])
            or old['round'] == data['round'] or any(old[k] != data[k] for k in ('quality', 'extent', 'fps'))
            or any(before[k] != after[k] for k in common)):
        raise ValueError('select a different round with matching passages, quality, clock and resolution')
    if old['round'] != digest({k: v for k, v in old.items() if k != 'round'}):
        raise ValueError('changed comparison manifest')
    old['shots'] = [shot for shot in old['shots'] if shot['id'] in common]
    for shot in old['shots']:
        for view in shot['views'].values():
            path = previous / view['movie']
            with path.open('rb') as f:
                if hashlib.file_digest(f, 'sha256').hexdigest() != view['sha256']:
                    raise ValueError(f'changed comparison movie {path}')
            view['movie'] = Path(os.path.relpath(path, root)).as_posix()
    return old


def player(root, data, prior):
    template = Path(__file__).with_name('visual_battery.html').read_text()
    content = json.dumps([data, prior]).replace('<', r'\u003c')
    (root / 'watch.html').write_text(template.replace('/*ROUNDS*/', content))
    (root / 'round.json').write_text(json.dumps(data, indent=2) + '\n')
    ballot = dict(round=data['round'], reviewer='', watched=[], issues=[])
    (root / 'blank.json').write_text(json.dumps(ballot, indent=2) + '\n')
    print(root / 'watch.html')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest='mode', required=True)
    listing = modes.add_parser('list')
    take = modes.add_parser('capture')
    take.add_argument('output', type=Path)
    take.add_argument('--target', required=True, choices=TARGETS)
    take.add_argument('--quality', choices=['low', 'medium', 'high', 'ultra'], default='high')
    take.add_argument('--full', action='store_true', help='2560 × 1440 in place of 960 × 540')
    build = modes.add_parser('build')
    build.add_argument('output', type=Path)
    build.add_argument('--previous', type=Path)
    for mode in (listing, take, build):
        mode.add_argument('--suite', choices=SUITES, default='player',
                          help='13 journeys, transition with two controls, engine examples only, original eight or classic six')
    rank = modes.add_parser('rank')
    rank.add_argument('output', type=Path)
    rank.add_argument('reviews', type=Path, nargs='*')
    rank.add_argument('--shared', action='store_true',
                      help='rank every review-*.json in this round and update the shared FINDINGS.md')
    rank.add_argument('--aliases', type=Path, help='JSON map of equivalent issue keys to one name')
    args = parser.parse_args()
    if args.mode == 'list':
        print(json.dumps(schedule(args.suite), indent=2))
    elif args.mode == 'capture':
        capture(args)
    elif args.mode == 'build':
        data = assemble(args.output, args.suite)
        old = comparison(data, args.previous, args.output) if args.previous else None
        player(args.output, data, old)
    else:
        from visual_findings import report, shared_report
        if args.shared:
            if args.reviews:
                parser.error('save review-*.json in the round directory before using --shared')
            shared_report(args.output.resolve(), args.aliases)
        elif args.reviews:
            report(args.output, [read(p) for p in args.reviews],
                   read(args.aliases) if args.aliases else {})
        else:
            parser.error('choose --shared or supply review files')


if __name__ == '__main__':
    main()
