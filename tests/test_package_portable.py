"""Package-only structural checks use non-executable headers, never user files."""
import importlib.util
import io
from pathlib import Path
import struct
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("package_portable", ROOT / "scripts/package_portable.py")
package = importlib.util.module_from_spec(spec)
spec.loader.exec_module(package)


def elf(kind=3):
    data = bytearray(192)
    data[:7] = b"\x7fELF\x02\x01\x01"
    struct.pack_into("<HHIQQ", data, 16, kind, 0x3E, 1, 0x1000, 64)
    struct.pack_into("<HHH", data, 52, 64, 56, 1)
    struct.pack_into("<IIQQQQQQ", data, 64, 1, 5, 128, 0x1000, 0, 64, 64, 4096)
    return data


def pe():
    data = bytearray(512)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 60, 64)
    data[64:68] = b"PE\0\0"
    struct.pack_into("<HHIIIHH", data, 68, 0x8664, 1, 0, 0, 0, 112, 0x0002)
    struct.pack_into("<H", data, 88, 0x20B)
    struct.pack_into("<I", data, 104, 0x1000)
    struct.pack_into("<IIII", data, 208, 128, 0x1000, 128, 384)
    struct.pack_into("<I", data, 236, 0x60000020)
    return data


def changed(data, offset, fmt, value):
    result = bytearray(data)
    struct.pack_into(fmt, result, offset, value)
    return result


class BinaryPreflightTests(unittest.TestCase):
    def test_input_read_is_bounded_before_preflight(self):
        class Source:
            def __init__(self):
                self.count = None

            def open(self, mode):
                self.assert_mode = mode
                source = self

                class Stream(io.BytesIO):
                    def read(self, size):
                        source.count = size
                        return super().read(size)

                return Stream(b"x" * 100)

        source = Source()
        with patch.object(package, "MAX_BINARY_BYTES", 64):
            with self.assertRaises(RuntimeError):
                package.read_binary(source, "linux-x86_64")
        self.assertEqual(source.count, 65)
        self.assertEqual(source.assert_mode, "rb")

    def test_valid_headers_and_both_linux_executable_kinds(self):
        self.assertTrue(package.validate_binary(elf(2), "linux-x86_64"))
        self.assertTrue(package.validate_binary(elf(3), "linux-x86_64"))
        self.assertTrue(package.validate_binary(pe(), "windows-x86_64"))
        self.assertFalse(package.validate_binary(elf(), "windows-x86_64"))
        self.assertFalse(package.validate_binary(pe(), "linux-x86_64"))

    def test_rejects_truncated_and_non_executable_elf(self):
        data = elf()
        invalid = {
            "20-byte signature": data[:20],
            "relocatable": elf(1),
            "wrong machine": changed(data, 18, "<H", 0xB7),
            "zero entry": changed(data, 24, "<Q", 0),
            "program table absent": changed(data, 56, "<H", 0),
            "program table outside file": changed(data, 32, "<Q", 1280),
            "load segment outside file": changed(data, 72, "<Q", 4096),
            "memory smaller than file": changed(data, 104, "<Q", 1),
            "not executable segment": changed(data, 68, "<I", 4),
            "entry outside loadable bytes": changed(data, 24, "<Q", 0x9000),
        }
        for name, damaged in invalid.items():
            with self.subTest(name=name):
                self.assertFalse(package.validate_binary(damaged, "linux-x86_64"))

    def test_rejects_truncated_pe_and_non_runnable_images(self):
        data = pe()
        invalid = {
            "header-only": data[:90],
            "invalid PE offset": changed(data, 60, "<I", 0),
            "wrong machine": changed(data, 68, "<H", 0xAA64),
            "DLL": changed(data, 86, "<H", 0x2002),
            "object": changed(data, 86, "<H", 0),
            "no sections": changed(data, 70, "<H", 0),
            "truncated optional": changed(data, 84, "<H", 2),
            "out-of-bounds dirs": changed(data, 196, "<I", 1),
            "zero entry": changed(data, 104, "<I", 0),
            "outside section": changed(data, 220, "<I", 4096),
            "non-executable section": changed(data, 236, "<I", 0x40000040),
            "outside entry": changed(data, 104, "<I", 0x9000),
        }
        for name, damaged in invalid.items():
            with self.subTest(name=name):
                self.assertFalse(package.validate_binary(damaged, "windows-x86_64"))


if __name__ == "__main__":
    unittest.main()
