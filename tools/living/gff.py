"""Writes KOTOR's GFF V3.2 files, as far as creatures and conversations need them.

A struct is a list of `(label, kind, value)`. A list's value is a list of
`(struct id, struct)`.
"""
import struct

KINDS = {"byte": 0, "word": 2, "short": 3, "dword": 4, "int": 5, "float": 8, "string": 10, "resref": 11, "text": 12, "list": 15}
SIMPLE = {"byte": "<I", "word": "<I", "dword": "<I", "short": "<i", "int": "<i", "float": "<f"}


class Gff:
    def __init__(self):
        self.structs, self.fields, self.labels = [], [], []
        self.data, self.indices, self.lists = bytearray(), bytearray(), bytearray()

    def label(self, name):
        if name not in self.labels:
            self.labels.append(name)
        return self.labels.index(name)

    def value(self, kind, value):
        """A field's four bytes: the value itself, or where it lies."""
        if kind in SIMPLE:
            return struct.pack(SIMPLE[kind], value)
        if kind == "list":
            at = len(self.lists)
            self.lists += struct.pack("<I", len(value)) + bytes(4 * len(value))
            for k, (number, fields) in enumerate(value):
                struct.pack_into("<I", self.lists, at + 4 + 4 * k, self.add(number, fields))
            return struct.pack("<I", at)
        at, text = len(self.data), value.encode("latin-1")
        if kind == "resref":
            self.data += struct.pack("<B", len(text)) + text
        elif kind == "string":
            self.data += struct.pack("<I", len(text)) + text
        else:
            # One text of the file's own, in English, in no string table.
            body = struct.pack("<iI", -1, 1 if text else 0)
            body += struct.pack("<II", 0, len(text)) + text if text else b""
            self.data += struct.pack("<I", len(body)) + body
        return struct.pack("<I", at)

    def add(self, number, fields):
        me = len(self.structs)
        self.structs.append(None)
        numbers = []
        for label, kind, value in fields:
            at = len(self.fields)
            self.fields.append(None)
            self.fields[at] = struct.pack("<II", KINDS[kind], self.label(label)) + self.value(kind, value)
            numbers.append(at)
        if len(numbers) == 1:
            where = numbers[0]
        else:
            where = len(self.indices) if numbers else 0xFFFFFFFF
            self.indices += b"".join(struct.pack("<I", n) for n in numbers)
        self.structs[me] = struct.pack("<III", number, where, len(numbers))
        return me


def write(kind, fields):
    """The bytes of a file of `kind` (`"UTC "`) with the struct `fields`."""
    gff = Gff()
    gff.add(0xFFFFFFFF, fields)
    labels = b"".join(name.encode().ljust(16, b"\0") for name in gff.labels)
    parts = [(b"".join(gff.structs), len(gff.structs)), (b"".join(gff.fields), len(gff.fields)),
             (labels, len(gff.labels)), (bytes(gff.data), None), (bytes(gff.indices), None), (bytes(gff.lists), None)]
    head, at = b"", 56
    for part, count in parts:
        head += struct.pack("<II", at, len(part) if count is None else count)
        at += len(part)
    return kind.encode() + b"V3.2" + head + b"".join(part for part, _ in parts)
