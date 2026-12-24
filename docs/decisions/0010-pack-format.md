---
status: accepted
date: 2026-12-23
---

# The pack format, version 1

## Context and problem statement

Record 0003 says that strategy data is stored in immutable packs with
manifests, and record 0004 that packs store flop decisions. This record fixes
the bytes of a pack.

A pack must let a reader find the data of one decision without reading the
whole file. It must be safe to read from many threads, written the same way
every time, and checkable. It must stay readable when the software learns to
store more, for example the values that safe re-solving of the turn needs.

## Considered options

- Byte order: little-endian or big-endian.
- The flop in a key: its number in the list of canonical flops, or its three
  card identifiers.
- Where blocks go: anywhere, with offsets in the index, or in one fixed order.
- Integrity: checksums only, cryptographic hashes only, or both.
- The manifest: JSON text, or a binary encoding.
- Compression: a general compressor in version 1, or none yet.
- One crate for everything, or the parts for readers without the
  dependencies of the writer.

## Decision outcome

The format is documented byte by byte in the crate `reisko-store`. In short:

**Layout.** All numbers are little-endian, the byte order of every platform
the project supports. A pack has four parts without gaps: a header of 96
bytes, the index, the blocks and the manifest. All positions count from the
start of the file. The header and the index entries have fixed sizes, and
every block starts at a multiple of 8 bytes, so a pack can be mapped into
memory later without a change to the format. Reading today uses positioned
reads, because the project has no `unsafe` code.

**Header.** The header starts with the magic number `REISKOPK` and the format
version. It states the position and the length of every part and holds a
checksum of the index, of the manifest and of itself. A reader checks it
before anything else.

**Index.** The index has one entry of 32 bytes per block, sorted by key, so a
block is found by binary search. A key is a canonical flop, a decision node
and a block kind. An entry holds the key, the encoding, the length and the
position of the block, and a checksum of its bytes. A lookup reads the header
and the index once, or about 18 entries of an index with 200,000 blocks, and
then one block.

**The flop** is stored as the identifiers of its three cards, in ascending
order, not as a number in a list. The key then does not depend on the order
of a list in another crate, and `reisko-store` does not need `reisko-cards`.
The cards must be the canonical flop of `reisko_cards::canonical_flop`. The
store checks that they are valid and ascending.

**Blocks** are stored in the order of the index, each at the next multiple of
8, with zeros in between. A set of blocks has exactly one layout: blocks
cannot overlap or leave gaps, and the same content gives the same bytes.

**Kinds and encodings.** The container does not look into a block. The kind
is a number that says what the bytes mean: 1 for action frequencies and 2 for
action values, 3 to 32,767 reserved for later kinds of this project, and
32,768 upward free for private use. The encoding is a number that says how
the bytes are stored. Version 1 defines 0, stored as they are. A reader that
does not know a kind or an encoding skips the block. A lookup of such a block
returns a typed "unsupported" result, never a guess. New kinds and encodings
do not need a new format version.

**Integrity** has two levels, and neither is a signature.

- CRC-32 checksums cover the header, the index, the manifest and every block.
  They protect against accidental damage: a reader notices a damaged byte in
  everything it reads, without reading the rest. The checksum is implemented
  in the crate in about 30 lines.
- SHA-256 hashes of the index and of the blocks are in the manifest. They
  name the content: `verify` recomputes them, `diff` compares them, and a
  result can be traced to the exact data it came from. They use the crate
  `sha2`, which is pure Rust.

Whoever changes a pack on purpose can also change its manifest and its
checksums. Protection against that needs signatures, which are out of scope.

**Manifest.** The manifest is JSON text at the end of the pack, written with
`serde_json`. It records the format version, the solver version, all
settings, the exploitability reached per flop, the generation date, the
content hashes, and the license and origin of the data. The date and the
solver version are passed in by the caller. JSON can be read without this
project, which matters for a record of origin and license. Numbers read back
exactly as written: the JSON parser runs with exact rounding.

**Limits.** A block has at most 1 MiB and the manifest at most 16 MiB. The
largest block of the kinds of this project, 1,176 hands with 255 numbers of
16 bits each, has about 600,000 bytes. With these limits a reader never
allocates more than a fixed amount for a part whose length a file states. The
index has no such limit, because a large library has a large index. A reader
checks the entries as it reads them and gives up at the first one that breaks
a rule, so a file that only claims a large index is refused after its first
entries. A block of frequencies or values lists 1,176 hands, and a reader
does not answer from one that lists another number. The date of the manifest
is a date of the calendar, and the settings have no key twice. The texts of
the manifest have at most 1,000 characters each and no control characters,
because tools print them.

**No general compression in version 1.** Quantization and suit isomorphism
come first. A block of frequencies for 1,176 hands and 3 actions takes 3,532
bytes at 8 bits, and a block of values 7,080 bytes at 16 bits. With 1,755
flops and 50 decisions that is about 0.9 GB per situation without any
compression, and 5.6 MB of index. Compression can be added per block through
the encoding field when measurements on real packs show what it saves. The
entry already holds the length of a block before and after encoding.

**Dependencies.** `reisko-store` without features has what a reader needs and
depends on `thiserror` only. The feature `manifest` adds the typed manifest
with `serde` and `serde_json`. The feature `write` adds the writer and the
full check of a pack with `sha2`, which brings six packages.

**Later format versions.** A change to the bytes of the header, the index or
the layout is a new format version. Readers support every published version.
A reader that meets a version it does not know returns a typed error and
reads nothing.

### Consequences

- Good: a lookup needs the header, the index and one block, and every byte it
  uses is checked.
- Good: packs are reproducible byte for byte, so content hashes identify
  them.
- Good: new kinds of blocks and compressed encodings fit without a new format
  version, and old readers skip them.
- Good: a reader does not need the hashing dependency.
- Bad: there are two integrity mechanisms to maintain.
- Bad: the fixed order of blocks rules out sharing one block between two
  keys. Equal blocks are stored twice until an encoding handles them.
- Bad: packs are larger than with compression until an encoding is added.
- Bad: the JSON text of a manifest depends on the JSON writer. A snapshot
  test pins it, so a change is noticed.
