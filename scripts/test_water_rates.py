"""Water's time budget must represent every journey and the slower side of every frame."""
import unittest
from argparse import Namespace

import player_routes
import water_rates as rates


def take(costs):
    return {'frames': [dict(cpu_ms=c, gpu_ms=g, pose=[n, 0], drawn=[1920, 1080])
                       for n, (c, g) in enumerate(costs)]}


class Budget(unittest.TestCase):
    def test_exact_input_track_at_film_rate_and_fractional_ticks_at_forty(self):
        for shot in rates.schedule('water'):
            for hz in [30, 40, 70]:
                track = rates.controls(shot, [1920, 1080], hz)
                self.assertEqual(track['frames'], shot['seconds'] * hz + 1)
                if 'edits' in track:
                    self.assertEqual(len(track['edits']), track['frames'])
                    variables = rates.scene_variables(track)
                    self.assertEqual(variables['THRUM_WATER_QUALITY'], 'high')
                if hz == 30 and shot['passage'] in player_routes.ROUTES:
                    captured = player_routes.replay(Namespace(**shot, fps=30, full=False, quality='high'))
                    self.assertEqual(captured['edits'], track['edits'])
                    self.assertEqual(captured['route'], track['route'])

    def test_one_slow_visit_cannot_hide_a_repeatable_slowdown(self):
        fast = take([(3, 12)] * 300)
        delayed = take([(3, 12)] * 270 + [(55, 12)] * 30)
        self.assertTrue(rates.summary([fast, delayed, fast], 30)['within_budget'])
        self.assertFalse(rates.summary([fast, delayed, delayed], 30)['within_budget'])
        self.assertFalse(rates.summary([fast], 30)['within_budget'])
        # A sustained stutter in a long scene can fit below the 95th percentile.
        short = take([(4, 17)] * 700 + [(4, 41)] * 30)
        result = rates.summary([short] * 3, 30)
        self.assertEqual(result['p95'], 17)
        self.assertEqual(result['worst_second'], 41)
        self.assertFalse(result['within_budget'])

    def test_short_or_different_visits_have_no_budget(self):
        fast = take([(3, 14)] * 120)
        other = take([(3, 14)] * 120)
        other['frames'][40]['drawn'] = [960, 540]
        with self.assertRaises(ValueError):
            rates.summary([fast, other, fast], 30)
        with self.assertRaises(ValueError):
            rates.summary([fast, take([(2, 1)] * 119)], 30)


if __name__ == '__main__':
    unittest.main()
