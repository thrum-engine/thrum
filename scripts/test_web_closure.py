"""Controls for the post-link shipping checks."""
import unittest

from web_closure import BASE, PROFILES, check, symbols


def count(value):
    first = value & 127
    return bytes([first]) if value < 128 else bytes([first | 128]) + count(value >> 7)


def blob(data):
    return count(len(data)) + data


def wasm(*crates):
    table = count(len(crates)) + b"".join(
        count(index) + blob(f"_RNtCs2h5ZN8JV5Xs_{len(name)}{name}9something".encode())
        for index, name in enumerate(crates))
    return (b"\0asm\1\0\0\0" + b"\0" + blob(blob(b"sourceMappingURL") + b"thrum_water")
            + b"\0" + blob(blob(b"name") + b"\1" + blob(table)))


class Linked(unittest.TestCase):
    def test_stripping_all_names_or_truncating_the_module_cannot_pass(self):
        for bad in [b"", b"\0asm\1\0\0\0", wasm(), wasm(*BASE)[:-1], wasm(*BASE) + b"\1\x80" * 6]:
            with self.assertRaises(ValueError):
                list(symbols(bad))

    def test_each_profile_checks_both_missing_and_extra_code(self):
        for label, (needed, banned) in PROFILES.items():
            with self.subTest(label=label):
                self.assertEqual(check(wasm(*needed), label)[2], [])
                for name in needed:
                    self.assertIn(f"missing {name}", check(wasm(*(needed - {name})), label)[2])
                for name in banned | {"thrum_cli", "thrum_cook", "thrum_link"}:
                    self.assertEqual(check(wasm(*needed, name), label)[2], [f"{name} references = 1"])

    def test_model_and_gpu_name_cannot_be_confused(self):
        _, counts, errors = check(wasm(*BASE, "thrum_water_model"), "water")
        self.assertEqual(errors, ["missing thrum_water"])
        self.assertEqual(counts["thrum_water"], 0)

    def test_a_realistic_multibyte_name_map(self):
        total, counts, errors = check(wasm(*BASE, *(["thrum_game"] * 400)), "flat")
        self.assertEqual((total, counts["thrum_game"], errors), (402, 401, []))


if __name__ == "__main__":
    unittest.main()
