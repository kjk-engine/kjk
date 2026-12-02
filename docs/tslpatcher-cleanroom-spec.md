# TSLPatcher Clean-Room Behavioral Specification

This document specifies the exact, implementation-ready behavioral contract for KJK's virtual TSLPatcher engine (`crates/patcher`). It covers mod discovery, INI parsing, token substitution, virtual copy-on-write patching of Odyssey resources and archives, headless NWScript compilation, deterministic `store::Store` caching, and black-box semantic parity verification.

---

## 1. Clean-Room Provenance & Scope

### 1.1 MIT License Wall & Agent Boundary
- **Provenance**: This specification is authored strictly from KJK's MIT-licensed workspace crates (`crates/fmt_odyssey`, `crates/vfs`, `crates/script_ncs`, `crates/store`, and `docs/MODS.md`), public BioWare Odyssey/Infinity binary format specifications, and standard TSLPatcher 1.2.x modder directive semantics (`changes.ini` / `namespaces.ini`).
- **Clean-Room Rule**: Implementers of `crates/patcher` (Agent B and future contributors) MUST build solely from this specification and KJK's workspace crates. Do not inspect, copy, or derive from any GPL/LGPL patcher codebase.
- **No External Verbatim Text**: All algorithms, error conditions, and edge-case rules below are self-contained behavioral contracts defined over KJK's data types.

### 1.2 Read-Only Virtual Materialization Contract
1. **Zero Install Mutation**: `crates/patcher` MUST NEVER create, modify, rename, or delete any file inside the base game installation (`install_root`), Steam Workshop directories, or the source mod directory (`tslpatchdata/`).
2. **Virtual Output Layer**: All patched and installed files are materialized into an isolated output directory (content-addressed inside `store::Store` or a caller-supplied staging `ModFolder`). That output directory mounts at highest precedence in `vfs::profile::Profile` (`LayerKind::ModFolder`) and supplies the patched `dialog.tlk` overlay to `vfs::resolver::Resolver`.
3. **Pure Format & Compiler Primitives**:
   - `fmt_odyssey`: pure `&[u8]` parsing and serialization (`tlk::Tlk`, `twoda::TwoDa`, `gff::{Gff, GffStruct, GffField, GffValue, LocString}`, `erf::{Erf, ErfKind, write}`, `rim::{Rim, write}`, `ssf::Ssf`, `ncs::Ncs`, `restype::ResType`, `text::{code_page, code_page_bytes}`).
   - `vfs`: read-only virtual resolution (`DirIndex`, `Profile`, `ProfileMount`, `Resolver`, `TalkTable`).
   - `script_ncs`: cross-platform NWScript compilation (`compile::compile`, `Catalog`).
   - `store`: atomic, content-addressed persistence (`Store`, `Key::of`, `write_atomically`).

---

## 2. Mod Layout & `namespaces.ini`

### 2.1 Patch Data Root Discovery
Given a mod package directory `mod_root`:
1. Index `mod_root` case-insensitively (e.g., via `vfs::DirIndex::build` or case-folding path lookup so POSIX case-sensitive filesystems match Windows mod layouts).
2. Locate the patch data root (`data_root`):
   - If a `tslpatchdata/` directory exists directly under `mod_root` (case-insensitive), `data_root = mod_root/tslpatchdata`.
   - Otherwise, if `namespaces.ini` or `changes.ini` exists directly under `mod_root` (case-insensitive), `data_root = mod_root`.
   - Otherwise, fail with `PatchError::MissingPatchData`.

### 2.2 `namespaces.ini` Resolution & Multi-Option Selection
Check for `namespaces.ini` (case-insensitive) inside `data_root` first; if absent there, check `mod_root/namespaces.ini`.

#### When `namespaces.ini` is present
Parse `namespaces.ini` using the INI grammar (Section 3):
1. **Option Discovery**:
   - Inspect `[Namespaces]` if present. Keys in `[Namespaces]` (e.g. `Namespace1=Main`, `Namespace2=Optional`) are evaluated in file appearance order. For each `(key, val)`:
     - If a section named `[<key>]` exists (the standard TSLPatcher layout where `[Namespaces]` maps `Namespace1=Display Label` and `[Namespace1]` holds its settings), bind that section.
     - Else if a section named `[<val>]` exists, bind that section.
   - If `[Namespaces]` is absent or empty, discover all `[Namespace<N>]` sections sorted by numeric `<N>` ascending.
   - If zero valid namespace sections exist, fail with `PatchError::InvalidNamespaces`.
2. **Per-Namespace Keys** (all keys case-insensitive):
   - `Name=<string>`: Display name for selection (defaults to the section name if omitted or empty).
   - `IniName=<filename>`: INI filename to execute instead of `changes.ini` (defaults to `changes.ini` if omitted or blank).
   - `DataPath=<relpath>`: Optional directory relative to `data_root` (or relative to `mod_root` if the normalized path begins with `tslpatchdata/`) holding this option's `IniName` and source assets. Path separators are normalized (`\` -> `/`), `..` segments are rejected (`PatchError::InvalidPath`), and missing/empty `DataPath` defaults to `.` (`data_root`).
   - `InfoName=<filename>`: Optional readme file (`.rtf` / `.txt`) for UI display; recorded in metadata if present, ignored during execution.
   - `Description=<string>`: Optional option description; ignored during execution.
3. **Selection Policy**:
   - The caller provides an optional `NamespaceSelector` (`ByName(&str)` matching `Name` or section name case-insensitively, or `ByIndex(usize)` 0-based into the ordered namespace list).
   - If `selector` is `None`:
     - If exactly one namespace exists, select it automatically.
     - If multiple namespaces exist, fail with `PatchError::NamespaceSelectionRequired { available }` so callers explicitly choose an install option rather than guessing.
   - If `selector` matches no entry, fail with `PatchError::UnknownNamespace`.

#### When `namespaces.ini` is absent
Use the single implicit default:
- `Name = "Default"`
- `DataPath = "."` (`data_root`)
- `IniName = "changes.ini"`

If the resolved `<DataPath>/<IniName>` does not exist (case-insensitive), fail with `PatchError::MissingChangesIni`.

---

## 3. INI Grammar (`changes.ini` & `namespaces.ini`)

### 3.1 Encoding & Line Normalization
1. Read raw bytes from disk. Strip a leading UTF-8 BOM (`0xEF 0xBB 0xBF`) if present.
2. Decode as UTF-8 when valid; otherwise decode byte-for-byte via `fmt_odyssey::text::code_page` so Windows-1252 / Windows-1251 mod strings round-trip losslessly.
3. Normalize `\r\n` and lone `\r` to `\n`.

### 3.2 Comments, Sections & Ordered Keys
1. **Whitespace & Blank Lines**: Trim leading and trailing ASCII whitespace (`' '`, `'\t'`) on each line. Skip empty lines.
2. **Comments**: A line whose first non-whitespace character is `;` is a full-line comment and ignored.
   - **No inline comment stripping on values**: Semicolons inside `key=value` lines MUST be preserved verbatim because TLK dialogue text, 2DA descriptions, and NWScript lines legitimately contain `;`.
3. **Section Headers**:
   - A line starting with `[` and containing `]` declares a section `[<name>]` (any trailing `; comment` after `]` is ignored; trailing non-comment garbage after `]` is a syntax error).
   - Section names are trimmed and matched **case-insensitively**.
   - Repeated `[Section]` headers merge their keys in document order.
4. **Key-Value Pairs**:
   - Split on the **first** `=` character: `key = value`. A non-empty, non-comment line without `=` or occurring before any `[Section]` fails with `PatchError::IniSyntax { line }`.
   - `key`: trimmed of surrounding ASCII whitespace, matched **case-insensitively**.
   - `value`: trimmed of surrounding ASCII whitespace around the `=` and line end; inner whitespace and quotes are preserved literally.
5. **Ordered Key Evaluation**:
   - Every section stores entries as an ordered `Vec<(String, String)>` preserving **file appearance order**. Do not store keys in an unordered hash map.
   - Indexed list sections (`[InstallList]`, `[TLKList]`, `[2DAList]`, `[GFFList]`, `[CompileList]`, `[HACKList]`, `[SSFList]`) and subsection action chains (`AddRow#`, `ChangeRow#`, `CopyRow#`, `AddColumn#`, `AddField#`, `ModifyField#`, etc.) MUST be evaluated strictly in INI appearance order, even if numeric suffixes skip numbers or appear out of sequence.

### 3.3 Path Normalization
All paths in INI directives undergo deterministic normalization:
1. Replace `\` with `/`.
2. Collapse consecutive `/` and strip leading `./` or `/`.
3. Reject any path containing a `..` component (`PatchError::InvalidPath`).
4. Lowercase for case-insensitive matching against `DirIndex` and virtual archive paths.
5. Canonical destination mapping:
   - `override` or `override/` -> virtual `override/` folder.
   - `.`, `\`, `/`, or empty string -> virtual root directory.
   - `modules/<name>.mod` | `modules/<name>.rim` | `modules/<name>.erf` -> virtual module archive.
   - `lips/<name>.mod` -> virtual lip archive.

### 3.4 TSLPatcher Metadata Keys (`!` Prefix)
Keys beginning with `!` control patcher behavior rather than naming data fields:
- `!Destination=<path>`: Target folder (`Override\`, `.`) or archive (`Modules\danm13.mod`) for the current resource/subsection.
- `!Filename=<name>`: Overrides the destination filename or archive resref (e.g., source `mod_npc.utc` written as `p_bastila.utc`).
- `!SaveName=<name>`: Alias for `!Filename` used in `[GFFList]` / `[CompileList]` subsections.
- `!ReplaceFile=<0|1>`: `1` allows overwriting an existing resource or archive entry; `0` preserves any existing resource and skips writing.
- `!DefaultDestination=<path>`: Section-level fallback destination applied to entries in that list/subsection that omit `!Destination=`.

Boolean flags accept `1`/`true`/`yes` (`true`) and `0`/`false`/`no` (`false`), case-insensitive; unrecognized boolean values return `PatchError::InvalidDirectiveValue`.

---

## 4. Canonical Section Execution Order

Regardless of the order sections appear inside `changes.ini`, the patcher MUST execute sections in this fixed pipeline:

```text
[Settings] ─▶ [TLKList] ─▶ [InstallList] ─▶ [2DAList] ─▶ [GFFList] ─▶ [CompileList] ─▶ [HACKList] ─▶ [SSFList]
```

**Why this order is mandatory**:
1. **`[Settings]`** establishes required-file preconditions, log verbosity, and optional script-saving behavior.
2. **`[TLKList]`** appends and modifies virtual `dialog.tlk` entries first so every `#StrRef<n>#` token has its final `u32` index before any table, GFF, script, byte patch, or soundset consumes it.
3. **`[InstallList]`** copies loose resources and archives into the virtual output layer before `[2DAList]`, `[GFFList]`, `[CompileList]`, `[HACKList]`, and `[SSFList]`, because mods frequently install base `.2da`, `.utc`/`.dlg`/`.ifo`, `.mod`, `.nss` include headers, or `.ssf` templates in `[InstallList]` and then patch or compile against them in later stages.
4. **`[2DAList]`** mutates `.2da` tables (including newly installed ones) and binds `#2DAMEMORY<n>#` and `#2DALINK<n>#` tokens to final row indices/labels/cells before GFF templates, NWScript sources, and byte patches read them.
5. **`[GFFList]`** patches GFF fields using both `#StrRef<n>#` and `#2DAMEMORY<n>#` / `#2DALINK<n>#` tokens, writing into `override/` or virtual module archives.
6. **`[CompileList]`** expands tokens in `.nss` source files, resolves `#include` headers across `data_root`, virtual `override/` (populated by `[InstallList]`), and base game resources, and compiles `.ncs` bytecode into `override/` or virtual module archives.
7. **`[HACKList]`** performs virtual copy-on-write byte-offset patching on target assets (such as precompiled `.ncs` or installed binaries) after all prior outputs exist in the virtual layer.
8. **`[SSFList]`** builds or updates 28-slot soundset files with `#StrRef<n>#` bindings.

Absent sections are treated as no-ops.

---

## 5. Token Environment & Substitution Rules

### 5.1 Token Environment State
The patcher maintains a deterministic `TokenEnv`:
- `strrefs: BTreeMap<String, u32>`: maps case-folded `strref<n>` keys to allocated 0-based `u32` `dialog.tlk` indices.
- `memory_2da: BTreeMap<String, String>`: maps case-folded `2damemory<n>` keys to captured string values (`RowIndex`, `RowLabel`, or cell text).
- `links_2da: BTreeMap<String, String>`: maps case-folded `2dalink<n>` keys to cross-table resolved indices or values.

### 5.2 StrRef Allocation (`#StrRef<n>#` / `StrRef<n>`)
1. When `[TLKList]` processes `StrRef<k>=<append_idx>`:
   - Read entry `<append_idx>` (0-based `usize`) from `append.tlk`. Out-of-bounds `<append_idx>` returns `PatchError::TlkIndexOutOfBounds`.
   - Append the `TlkEntry` to the virtual `dialog.tlk` via `Tlk::append`, receiving `allocated = virtual_tlk.entries.len() as u32` (prior to push, 0-based).
   - Bind `"strref<k>" -> allocated` in `TokenEnv.strrefs`.
2. `[TLKList]` `Modify` entries update existing `dialog.tlk` entries in place and do not shift appended indices.
3. **Resolution**:
   - In delimited form `#StrRef<k>#` (case-insensitive): expands to decimal string `allocated.to_string()`.
   - In bare typed/numeric form `StrRef<k>` (accepted in GFF `StrRef=`/`Value=`, `[SSFList]` slots, and `[HACKList]` `StrRef` values): resolves directly to `u32` `allocated`.
   - `-1`, `****`, or `4294967295` in `StrRef` / SSF contexts resolves to `0xFFFF_FFFF` (`u32::MAX`, no string).
   - Referencing an unbound `#StrRef<k>#` or `StrRef<k>` fails immediately with `PatchError::UndefinedToken`.

### 5.3 `2DAMEMORY` Capture & `High()` Expression
Inside `[2DAList]` row actions (`AddRow#`, `ChangeRow#`, `CopyRow#`), keys matching `2DAMEMORY<n>=<target>` (case-insensitive) capture a value **after** all cell and row-label mutations on the affected row complete:
- `RowIndex`: the 0-based row index (`row_idx.to_string()`) in `table.cells`.
- `RowLabel`: the row's header label string (`code_page(&table.row_labels[row_idx])`).
- `LabelIndex`: if a column named `label` exists (case-insensitive), the trimmed cell text in column `label` of `row_idx`; otherwise falls back to `RowLabel`.
- `<ColumnName>`: the trimmed cell text in the named column (case-insensitive) of `row_idx`. If the column does not exist, fail with `PatchError::Unknown2daColumn`. If the cell is `****` or empty, store `"****"` (or `""` if the cell literally held `""`).

#### `High()` Max-Row Expression
`High()` evaluates dynamically against the current table state:
- **In `ChangeRow#` / `CopyRow#` `RowIndex=High()` or `RowLabel=High()`**: selects the current last row index `table.cells.len().saturating_sub(1)` (fails if the table has zero rows).
- **In `AddRow#` / `CopyRow#` `RowLabel=High()`**: assigns the newly added row's header label to its own 0-based row index (`new_row_idx.to_string()`), i.e. the new highest row index after append.
- **In cell values (`Col=High()` or `Col=High()+1`)**: `High()` evaluates to `table.cells.len().saturating_sub(1)` (for an already-pushed row in `AddRow#`/`CopyRow#`, this equals the new row's index; before append, `len - 1`). Simple integer offsets `High()+<int>` and `High()-<int>` are supported as arithmetic adjustments on that integer.

### 5.4 `2DALINK<n>` Cross-Table Lookup Resolution
`Store2DALINK` / `2DALINK<n>` provides cross-table row linkage across `[2DAList]` tables (for example, linking `spells.2da`, `feat.2da`, `classes.2da`, or `baseitems.2da`):
1. **Capture Form (`Store2DALINK` / `Store2DALINK<n>`)**:
   - Inside a `[2DAList]` row action, `Store2DALINK<n>=<target>` (using the same `<target>` grammar as `2DAMEMORY<n>=`, i.e. `RowIndex | RowLabel | LabelIndex | <ColumnName>`) records `"2dalink<n>" -> value` in `TokenEnv.links_2da`.
   - If `Store2DALINK=<memory_id>` is written without a numeric suffix on `Store2DALINK`, store under `"2dalink0"` (or the referenced `<memory_id>`).
2. **Cross-Table Lookup Form (`2DALINK<n>`)**:
   - Inside a `[2DAList]` table subsection or `[2DAList]` global lookup key, `2DALINK<n>=<table.2da>:<column>:<match_value>` (or `[2DALINK<n>]` subsection with `Table=`, `Column=`, `Value=`, optional `ReturnColumn=` defaulting to `RowIndex`) reads `<table.2da>` from the current virtual state (virtual `override/` first, then `Resolver::two_da`), locates the first row whose `<column>` matches `TokenEnv`-expanded `<match_value>` (case-insensitive, trimmed), and binds `"2dalink<n>"` to the matching row's `ReturnColumn` (default `RowIndex`).
   - If the target table or matching row is not found, fail with `PatchError::LinkLookupFailed`.
3. **Substitution**:
   - `#2DALINK<n>#` (and bare `2DALINK<n>` in numeric/typed contexts) resolves from `TokenEnv.links_2da`.

### 5.5 Substitution Contexts & Single-Pass Rule
- **Single-Pass Expansion**: Scan strings left-to-right for `#<TokenName>#` delimiters (case-insensitive `StrRef<n>`, `2DAMEMORY<n>`, `2DALINK<n>`). Substituted output is NOT re-scanned for tokens. An unmatched `#...#` matching one of these three prefixes raises `PatchError::UndefinedToken`; unrelated `#` characters (such as C preprocessor `#include` or NWScript comments) are left untouched.
- **2DA Cells**: Expand all tokens in cell values and `DefaultValue=` before storing bytes via `code_page_bytes`.
- **GFF Values**:
  - `String` (`CExoString`) and `ResRef` (`CResRef`): expand tokens in text; `ResRef` is lowercased and validated to `<= 16` ASCII bytes (`PatchError::ResRefTooLong`).
  - `LocString`: expand tokens in `StrRef=` (`u32`) and in each `lang<id>=` substring.
  - Numeric (`Byte`, `Char`, `Word`, `Short`, `Dword`, `Int`, `Dword64`, `Int64`, `Float`, `Double`, `StrRef`): expand tokens and parse into the target numeric width with overflow checking.
- **`.nss` Script Source (`[CompileList]`)**: Expand all `#StrRef<n>#`, `#2DAMEMORY<n>#`, and `#2DALINK<n>#` tokens across the `.nss` source (and mod-local includes loaded from `data_root`) **prior** to lexing/compiling with `script_ncs::compile::compile`.
- **SSF Sound Slots (`[SSFList]`)**: Expand tokens or `StrRef<n>` / `2DAMEMORY<n>` / `2DALINK<n>` into `u32` slot values.

---

## 6. Per-Section Directive Semantics

### 6.1 `[Settings]`
| Key | Behavior in Headless Virtual Execution |
|---|---|
| `WindowCaption` | Metadata only; ignored for output and cache key. |
| `LookupGameFolder` | Ignored (`install_root` is provided read-only by caller). |
| `ConfirmMessage` | Metadata only; never prompts or blocks headless execution. |
| `LogLevel` | Sets diagnostic verbosity (`0..=4`); never alters virtual output bytes or cache key. |
| `Required` | Comma- or semicolon-separated relative paths (e.g. `Override\foo.2da;Modules\danm13.mod`) that MUST exist in the base world / `Resolver` / `data_root` before patching begins. Missing any required target returns `PatchError::MissingRequiredFile`. |
| `RequiredMsg` | Custom message included in `PatchError::MissingRequiredFile` when `Required` fails. |
| `PlaintextLog` | Controls whether a diagnostic text log is attached to the execution report; never written into `install_root`. |
| `SaveProcessedScripts` | When `1`, retains token-expanded `.nss` source copies in the patch report's diagnostics (never written to `install_root` or `tslpatchdata/`). |
| `BackupFiles` / `InstallerMode` | Ignored (copy-on-write virtual layer never overwrites originals). |

### 6.2 `[TLKList]`
1. **Source Table**:
   - `AppendFile=<filename>` overrides the append table filename (defaults to `append.tlk` inside `DataPath` / `data_root`).
   - If `[TLKList]` contains any `StrRef<n>=` entries (or `Modify` entries referencing append entries), parse the append table via `fmt_odyssey::tlk::Tlk::parse`.
2. **Base Virtual Table**:
   - Clone the base world's `dialog.tlk` (`Resolver::talk.get()`) into a mutable `Tlk` (or initialize an empty `Tlk { language: 0, entries: Vec::new(), lent: BTreeMap::new() }` if none exists).
3. **Directives (in INI order)**:
   - `StrRef<n>=<append_idx>`: Reads `append_tlk.entries[append_idx]`, appends it to `virtual_tlk` via `Tlk::append`, preserving `flags`, `sound`, `volume_variance`, `pitch_variance`, `text`, and `sound_length`, and binds `StrRef<n>` -> new 0-based index in `TokenEnv`.
   - `Modify<k>=<section_or_strref>`: Updates an existing entry (`< base_len` or already appended) in `virtual_tlk.entries` without shifting indices. Look up `[Modify<k>]` (or if value is `<strref>` directly, `[Modify<k>]` or `[StrRef<k>]`):
     - `StrRef=<target_idx>`: target index in `virtual_tlk.entries`.
     - Source payload: either `AppendIndex=<append_idx>` (copies fields from `append_tlk.entries[append_idx]`) or explicit overrides `Text=<string>`, `Sound=<resref>`, `SoundLength=<f32>`, `Flags=<u32>`, `VolumeVariance=<u32>`, `PitchVariance=<u32>`.
     - Any omitted field preserves the existing entry's `flags`, `sound`, `volume_variance`, `pitch_variance`, `text`, or `sound_length`. When `Text=` is updated, ensure `tlk::TEXT_PRESENT` (`0x01`) is set if non-empty; when `Sound=` is updated to a non-empty resref, ensure `tlk::SOUND_PRESENT` (`0x02`) is set (and lowercase/truncate/validate `<= 16` ASCII bytes).
4. **Output**:
   - If `[TLKList]` mutated `virtual_tlk`, serialize with `virtual_tlk.write()` (`TLK V3.0`) and write `dialog.tlk` to the virtual output root.

### 6.3 `[InstallList]`
1. **Folder Entries**:
   - `[InstallList]` maps `install_folder<n>=<dest_path>` in INI order.
   - For each entry, inspect section `[install_folder<n>]` (case-insensitive).
2. **File Directives inside `[install_folder<n>]` (in INI order)**:
   - `File<k>=<source_name>`: installs `<source_name>` from `DataPath`/`data_root` with default `replace = false` (`!ReplaceFile=0`).
   - `Replace<k>=<source_name>`: installs `<source_name>` from `DataPath`/`data_root` with default `replace = true` (`!ReplaceFile=1`).
   - Optional per-file subsection `[<source_name>]` (case-insensitive) may override:
     - `!Destination=<path>` (overrides `install_folder<n>`'s `<dest_path>`)
     - `!Filename=<target_name>` (renames the destination file/resref)
     - `!ReplaceFile=<0|1>` (explicitly overrides `replace`)
   - Section-level `!DefaultDestination` / `!ReplaceFile` in `[install_folder<n>]` apply when not overridden by the file's own directive/subsection.
3. **Conflict / Skip vs Error Rules**:
   - If `<source_name>` does not exist in `DataPath` / `data_root`: fail with `PatchError::MissingModFile`.
   - Check destination existence:
     - For loose destinations (`override/`, root, `streamwaves/`, `streamvoice/`, `movies/`, etc.): check the virtual output layer first, then `DirIndex` / `Resolver` for `override/` or root paths.
     - For archive destinations (`modules/<name>.mod|.rim|.erf`, `lips/<name>.mod`): check if `(resref, restype)` already exists in the virtual/base archive.
   - If the target exists and `replace == false`: skip writing and emit a diagnostic skip note (do NOT error).
   - If the target does not exist or `replace == true`: write/overwrite the bytes into the virtual output layer or virtual archive.

### 6.4 `[2DAList]`
1. **Table Entries**:
   - `[2DAList]` maps `Table<n>=<table_name>.2da` in INI order.
   - Load `<table_name>.2da`: check virtual output layer (`override/<table_name>.2da`) first, then `Resolver::two_da(<table_name>)`. If absent or unparseable, fail with `PatchError::MissingResource` / `PatchError::Format`.
   - Locate subsection `[<table_name>.2da]` (fallback `[Table<n>]` if present).
2. **Subsection Actions (in INI order)**:
   - **`AddRow<k>=<sub_section>`**:
     1. Read `[<sub_section>]`.
     2. If `ExclusiveColumn=<col_name>` is set: look up `<col_name>` in `table.columns` (case-insensitive). Expand tokens on the subsection's `<col_name>` value, and search `table.cells` for the first row whose `<col_name>` cell matches (case-insensitive, trimmed).
        - If found (`existing_idx`): target `row_idx = existing_idx` (do NOT append a new row).
        - If not found: append a new row initialized with `b"****"` across all columns, `row_labels.push(new_idx.to_string().into_bytes())`, and set `row_idx = new_idx`.
     3. If `ExclusiveColumn=` is not set: append a new row as above.
     4. Apply `RowLabel=<val>` if present (supporting `High()` and token expansion).
     5. Apply all `<ColumnName>=<val>` assignments (token-expanded + `High()` evaluated). Unknown column names in `[<sub_section>]` (excluding `RowLabel`, `ExclusiveColumn`, `2DAMEMORY*`, `Store2DALINK*`, `!*`) return `PatchError::Unknown2daColumn`.
     6. Evaluate `2DAMEMORY<n>=...` and `Store2DALINK<n>=...` against `row_idx`.
   - **`ChangeRow<k>=<sub_section>`**:
     1. Select existing `row_idx`:
        - `RowIndex=<n|High()>`: parse 0-based index (fail with `PatchError::RowOutOfBounds` if `>= table.cells.len()`).
        - `RowLabel=<val|High()>`: find first row where `table.row_labels[i]` (trimmed) equals `<val>` ignoring ASCII case.
        - `LabelIndex=<val>`: find first row where the `"label"` column cell matches `<val>` ignoring ASCII case (`table.find("label", val)`).
        - If none of those keys are provided or no row matches, fail with `PatchError::RowNotFound`.
     2. Apply `RowLabel=<val>` (if modifying label alongside `RowIndex=`/`LabelIndex=`) and all `<ColumnName>=<val>` cell overrides.
     3. Evaluate `2DAMEMORY<n>=...` and `Store2DALINK<n>=...` against `row_idx`.
   - **`CopyRow<k>=<sub_section>`**:
     1. Select source `src_idx` using `RowIndex=`, `RowLabel=`, or `LabelIndex=` (same resolution rules as `ChangeRow#`).
     2. If `ExclusiveColumn=<col_name>` is set and an existing row already matches the new row's `<col_name>` value (after applying subsection overrides over the copied source row), reuse that existing row instead of appending; otherwise append a clone of `table.cells[src_idx]` with `row_labels.push(new_idx.to_string().into_bytes())`.
     3. Apply `RowLabel=` and `<ColumnName>=` overrides onto the target row.
     4. Evaluate `2DAMEMORY<n>=...` and `Store2DALINK<n>=...` against the target row.
   - **`AddColumn<k>=<sub_section>`**:
     1. Read `ColumnLabel=<name>` (required; fail if missing or duplicate of an existing column unless `AllowDuplicate=1`—if duplicate without overwrite, return `PatchError::Duplicate2daColumn`).
     2. Read `DefaultValue=<val>` (token-expanded; defaults to `"****"` if omitted).
     3. Append `ColumnLabel` to `table.columns` and `DefaultValue` to every existing row in `table.cells`.
     4. Apply per-row overrides in `[<sub_section>]`:
        - `I<row_idx>=<val>`: sets cell at row index `<row_idx>` in the new column.
        - `L<row_label>=<val>`: sets cell at the row matching `row_labels` `<row_label>` in the new column.
3. **Output**:
   - Serialize via `table.write()` (`TwoDa::write`, preserving `column_separator` and `row_separator`) and write to virtual `override/<table_name>.2da` (or `!Destination` if specified).

### 6.5 `[GFFList]`
1. **File Entries**:
   - `[GFFList]` lists `File<n>=<filename>` (default `replace = false` unless `!ReplaceFile=1`) or `Replace<n>=<filename>` (default `replace = true`).
   - Look up subsection `[<filename>]` (fallback `[File<n>]` / `[Replace<n>]`).
2. **Metadata & Source Loading**:
   - `!Destination=<path>` defaults to `Override\`.
   - `!Filename=<name>` / `!SaveName=<name>` defaults to `<filename>`.
   - Resolve source GFF bytes:
     - If `replace == true` and `<filename>` exists in `DataPath`/`data_root`: read from `data_root` (if `!ReplaceFile=0` and destination already exists, skip per Section 6.3).
     - Otherwise, check existing destination (virtual layer -> target archive -> `Resolver::read(resref, restype)`), falling back to `data_root/<filename>` when absent from the base world.
   - Parse with `fmt_odyssey::gff::Gff::parse`.
3. **Field Actions (in INI order)**:
   - `AddField<k>=<sub_section>`: creates a new `GffField` (or appends a `GffStruct` to a `List`) at `Path`.
   - `ModifyField<k>=<sub_section>`: updates an existing `GffField` (or `GffStruct` `StructId`) at `Path`; if the target field does not exist, fail with `PatchError::MissingGffPath` (unless `CreateIfMissing=1`).
4. **Field Subsection Keys (`[<sub_section>]`)**:
   - `Path=<path>`: `\`- or `/`-separated navigation path from `gff.root` (empty/`\` = root struct):
     - Segment `<Label>` traverses into `GffValue::Struct` field `<Label>` (matching `GffStruct::get` last-wins semantics).
     - Segment `<ListLabel>(<idx>)` or `<ListLabel>\<idx>` traverses into element `<idx>` of `GffValue::List` `<ListLabel>`.
   - `Label=<name>`: 1..=16 ASCII byte field label.
   - `FieldType=<type>`:
     - Integers: `Byte` (`u8`), `Char` (`i8`), `Word` (`u16`), `Short` (`i16`), `DWord` / `Uint32` (`u32`), `Int` / `Int32` (`i32`), `DWord64` (`u64`), `Int64` (`i64`).
     - Floating-point: `Float` (`f32::to_bits`), `Double` (`f64::to_bits`).
     - Strings/Bytes: `ExoString` / `CExoString` / `String` (`GffValue::String`), `ResRef` / `CResRef` (`GffValue::ResRef`, lowercased, `<= 16` bytes), `Void` (`GffValue::Void`, hex-decoded bytes).
     - Localized: `ExoLocString` / `CExoLocString` / `LocString` (`GffValue::LocString`):
       - `StrRef=<val>`: sets `LocString.strref` (supports `u32`, `-1`, `StrRef<n>`, `#StrRef<n>#`, `#2DAMEMORY<n>#`, `#2DALINK<n>#`). On `ModifyField#`, if `StrRef=` is omitted, preserve existing `loc.strref`.
       - `lang<id>=<text>`: sets or updates `(id, code_page_bytes(&expanded_text))` in `loc.strings`, preserving all other language entries on `ModifyField#`.
     - Aggregates & Vectors:
       - `Struct` (`GffValue::Struct` or appending a `GffStruct` into a parent `GffValue::List` when `Path` names a `List` field; uses `TypeId=<u32>` defaulting to `0`). Nested `AddField<m>=<child_sub>` keys inside a `Struct` subsection recursively populate the newly created struct's fields.
       - `List` (`GffValue::List(vec![])`).
       - `Orientation` (`[f32; 4]` bits parsed from 4 comma/space-separated floats).
       - `Position` / `Vector` (`[f32; 3]` bits parsed from 3 comma/space-separated floats).
       - `StrRef` (`GffValue::StrRef(u32)`).
   - `Value=<val>`: scalar, string, or token expression (`#StrRef<n>#`, `StrRef<n>`, `#2DAMEMORY<n>#`, `2DAMEMORY<n>`, `#2DALINK<n>#`, `2DALINK<n>`).
5. **Output**:
   - Serialize with `Gff::write()` and write to `!Destination` (`override/` or virtual archive).

### 6.6 Module & Lip Archives (`Modules\*.mod` / `.rim` / `.erf` / `Lips\*.mod`)
Any directive (`[InstallList]`, `[GFFList]`, `[CompileList]`, `[HACKList]`, `[SSFList]`) targeting an archive path (`modules/<name>.mod|.rim|.erf` or `lips/<name>.mod`) executes via copy-on-write virtual archive assembly:
1. **Load Base Archive**:
   - Check the virtual output layer first so multiple directives targeting the same archive accumulate into a single output archive.
   - Otherwise, read the archive from `install_root` (via `DirIndex`).
   - Parse entries using `Erf::parse` (for `.mod`/`.erf`/`.sav`/`.hak`) or `Rim::parse` (for `.rim`), slicing each `(resref, restype, bytes)` in original archive order.
   - If the target archive does not exist on disk yet:
     - For `.mod` or `.erf`, initialize an empty resource list (e.g. `ErfKind::Mod` or `ErfKind::Erf`).
     - For `.rim`, fail with `PatchError::MissingArchive` (new `.rim` archives are not synthesized from scratch).
2. **Apply Entry Mutation**:
   - Key is `(resref.to_ascii_lowercase(), restype)`. Validate `resref.len() <= 16` and `resref.is_ascii()`.
   - If `(resref, restype)` already exists in the archive:
     - If `replace == true`, overwrite its `Vec<u8>` in place (preserving entry position).
     - If `replace == false`, skip and record a diagnostic skip note.
   - If absent, append `(resref, restype, bytes)` to the archive's resource list.
3. **Serialize Deterministically**:
   - Write `.mod` / `.erf` via `fmt_odyssey::erf::write(kind, &resources)` (zeroed build year/day, deterministic key/resource ordering).
   - Write `.rim` via `fmt_odyssey::rim::write(&resources)`.
   - Store the resulting bytes at the normalized virtual archive path (e.g., `modules/<name>.mod`).

### 6.7 `[CompileList]`
1. **Script Entries**:
   - `[CompileList]` lists `File<n>=<script>.nss` or `Replace<n>=<script>.nss` (and optional `!DefaultDestination=`).
   - Subsection `[<script>.nss]` (optional) supports `!Destination=` (default `Override\`), `!SourceFile=` (default `<script>.nss`), `!Filename=` / `!SaveName=` (default `<stem>.ncs`), and `!ReplaceFile=` (default `1` in `[CompileList]`).
2. **Pre-Compilation Token Expansion**:
   - Read source `.nss` bytes from `DataPath` / `data_root`.
   - Expand all `#StrRef<n>#`, `#2DAMEMORY<n>#`, and `#2DALINK<n>#` tokens across the source text.
3. **Include Resolution Order**:
   When `script_ncs::compile::compile` encounters `#include "<inc>"`:
   - `nwscript` is handled internally by `script_ncs::Catalog` (built once from `Resolver::read("nwscript", ResType::NSS)`).
   - All other includes are searched in strict priority order:
     1. `DataPath` / `data_root`: `<inc>.nss` (case-insensitive), with `TokenEnv` expansion applied.
     2. Virtual output layer `override/<inc>.nss` (case-insensitive, capturing `.nss` files placed by `[InstallList]`), with `TokenEnv` expansion applied.
     3. Base world `Resolver::read(&inc, ResType::NSS)`.
   - If not found in any source, `script_ncs::compile::compile` fails with `the include <inc> is not found`, surfaced as `PatchError::ScriptCompile`.
4. **Compilation & Output**:
   - Compile cross-platform using `script_ncs::compile::compile(&out_resref, &expanded_source, &include_reader, &catalog)`.
   - Serialize via `Ncs::write()` and inject `<out_resref>.ncs` into `!Destination` (`override/` or virtual archive, honoring `!ReplaceFile`).

### 6.8 `[HACKList]`
1. **Virtual Copy-on-Write Constraint**:
   - `[HACKList]` MUST operate exclusively on buffers staged in the virtual output layer (cloned from `[InstallList]`, `[CompileList]`, `data_root`, target virtual archives, or read-only base `Resolver` reads). It never modifies files in `install_root`.
2. **Entries & Directives**:
   - `[HACKList]` lists `File<n>=<filename>` (or `Replace<n>=<filename>`).
   - Subsection `[<filename>]` supports `!Destination=` (default `Override\`), `!Filename=`, `!ReplaceFile=`.
   - Load target bytes (virtual destination -> `data_root` -> `Resolver`), then apply offset writes in INI order:
     - **Indexed sub-directive form** (`Patch<k>=<sub_section>` / `Hack<k>=<sub_section>`): `[<sub_section>]` defines `Offset=<hex_or_dec>`, `Type=Byte|Word|DWord|StrRef|2DAMEMORY|Hex|Bytes`, optional `Endian=little|big` (default `little`), and `Value=<literal_or_token>`.
     - **Inline offset form** (`<offset>=<spec>`): `<offset>` is `0x<hex>` or decimal `usize`; `<spec>` is `<Type>:<Value>`, a token (`#StrRef<n>#`, `#2DAMEMORY<n>#`, `#2DALINK<n>#`), or a space-separated / continuous hex byte sequence (`Hex`).
3. **Bounds & Overlap Safety**:
   - Parse `offset` as `usize` (`0x` prefix = hexadecimal, otherwise decimal).
   - Compute `patch_bytes: Vec<u8>` according to `Type` and `Endian` (with `TokenEnv` expansion).
   - **Out-of-bounds check**: if `offset.checked_add(patch_bytes.len()).is_none_or(|end| end > buf.len())`, fail with `PatchError::HackOutOfBounds { file, offset, len, file_len }`.
   - **Overlapping-offset collision detection**: maintain the set of patched intervals `[start, end)` for the file; if `[offset, offset + patch_bytes.len())` overlaps any prior interval in the same `[HACKList]` pass, fail with `PatchError::HackOverlap { file, range_a, range_b }`.
   - Write patched bytes back to `!Destination`.

### 6.9 `[SSFList]`
1. **Entries**:
   - `[SSFList]` lists `File<n>=<filename>.ssf` (or `Replace<n>=<filename>.ssf`).
   - Subsection `[<filename>.ssf]` supports `!Destination=` (default `Override\`), `!Filename=`, `!ReplaceFile=`.
   - Load existing `.ssf` (virtual output layer -> `data_root` -> `Resolver::read(resref, ResType::SSF)`) via `fmt_odyssey::ssf::Ssf::parse`, or initialize `Ssf { offset: 12, strrefs: vec![u32::MAX; 28] }` when creating a new soundset. Ensure `strrefs.len() >= 28` (pad missing slots with `0xFFFF_FFFF`).
2. **28-Slot Soundset Mapping** (keys matched case-insensitively, accepting both spaced names and space-stripped aliases):
   | Slot Index | Canonical INI Key | Alias |
   |---|---|---|
   | `0..=5` | `Battlecry 1` .. `Battlecry 6` | `Battlecry1` .. `Battlecry6` |
   | `6..=8` | `Selected 1` .. `Selected 3` | `Selected1` .. `Selected3` |
   | `9..=11` | `Attack 1` .. `Attack 3` | `Attack1` .. `Attack3` |
   | `12..=13` | `Pain 1` .. `Pain 2` | `Pain1` .. `Pain2` |
   | `14` | `Low health` | `Lowhealth` |
   | `15` | `Death` | — |
   | `16` | `Critical hit` | `Criticalhit` |
   | `17` | `Target immune` | `Targetimmune` |
   | `18` | `Lay mine` | `Laymine` |
   | `19` | `Disarm mine` | `Disarmmine` |
   | `20` | `Begin stealth` | `Beginstealth` |
   | `21` | `Begin search` | `Beginsearch` |
   | `22` | `Begin unlock` | `Beginunlock` |
   | `23` | `Unlock failed` | `Unlockfailed` |
   | `24` | `Unlock succeeded` | `Unlocksucceeded` |
   | `25` | `Separated from party` | `Separatedfromparty` |
   | `26` | `Rejoined party` | `Rejoinedparty` |
   | `27` | `Poisoned` | — |
3. **Slot Values & Output**:
   - Each slot accepts `StrRef<n>`, `#StrRef<n>#`, `#2DAMEMORY<n>#`, `#2DALINK<n>#`, integer `u32`, or `-1` / `****` (`0xFFFF_FFFF`).
   - Serialize via `Ssf::write()` and write to `!Destination`.

---

## 7. Deterministic Store Caching & Semantic Parity Criteria

### 7.1 Content-Hashed Cache Key (`store::Store`)
Materialized virtual patch outputs are stored under `store::Store` using versioned kind `"vpatch-v1"` (matching `store::Store::superseded` `<name>-v<N>` lifecycle rules).

The cache key is computed with `store::Key::of("kjk-vpatch-v1", inputs)` from the canonical byte sequence of:
1. **Target Game**: `game.key().as_bytes()` (`"k1"` or `"tsl"`).
2. **Install Base World Digest**:
   - `vfs::fingerprint` world digest covering `chitin.key`, `data/`, `modules/`, `override/`, `patch.erf`, `rims/`, and Workshop items (when enabled).
   - **Plus `dialog.tlk` BLAKE3 digest**: explicitly included alongside the world digest because `[TLKList]` appends directly onto the base `dialog.tlk` even though co-op world fingerprints exclude `dialog.tlk`.
3. **Profile & Virtual Layer Order**:
   - `Profile::digest()` (capturing `uses_override`, `uses_workshop`, and ordered `layers`).
   - `ProfileMount::content_digest()` (capturing exact contents of all enabled prior `ModFolder` layers in ascending precedence).
4. **Ordered Mod Chain**: for each mod patch step in install order:
   - Deterministic `tslpatchdata` tree digest: iterate `DirIndex` entries in sorted lowercased relative-path order (skipping `vfs::system_file`), feeding `(rel.len() as u64).to_le_bytes()`, `rel.as_bytes()`, and `blake3_file(path)` into a BLAKE3 hasher.
   - Selected namespace canonical tuple: `(section_name, name, ini_name, data_path)` in lowercased normalized form.

**Atomic Materialization**:
- Write each output file in the materialized virtual tree via `store::write_atomically`, followed by a canonical manifest file (also written via `store::write_atomically`) listing every materialized relative path and its BLAKE3 digest.
- On cache hit, verify the manifest and output files exist before skipping materialization; on any missing/corrupt entry, re-materialize atomically.

### 7.2 Black-Box Semantic Parity Criteria
Verification tests compare `crates/patcher` outputs against reference patched outputs by **parsed semantic equivalence**, ignoring non-semantic binary layout differences (padding, label-table ordering, string-pool deduplication order, build timestamps, or `GFF` record ordering):

| Format | Semantic Equality Contract |
|---|---|
| **`TwoDa`** | `a.columns` equals `b.columns` (ASCII case-insensitive), `a.row_labels` equals `b.row_labels` (trimmed), and for every `(r, c)`, either both cells satisfy `fmt_odyssey::is_blank` or `a.cells[r][c].trim_ascii() == b.cells[r][c].trim_ascii()`. |
| **`Gff`** | Equal `file_type`, equal `root.id`, and recursively equal field maps per `GffStruct` (resolving duplicate labels by `GffStruct::get` last-wins semantics): matching `GffValue` variant and payload (`Float`/`Double`/`Vector`/`Orientation` compared by IEEE-754 value or exact bits; `LocString` compared by `strref` and language-id map; `List` compared element-by-element in order). Ignores header offsets, struct/field/label index ordering, and unreached padding. |
| **`Tlk`** | Equal `language`, equal `entries.len()`, and for each index `i`: equal `flags`, `sound.to_ascii_lowercase()`, `volume_variance`, `pitch_variance`, `sound_length`, and `text` (compared when `TEXT_PRESENT` bit `0x01` is set). |
| **`Erf` / `Rim`** | Equal archive kind (`ErfKind` or `Rim`), and identical `BTreeMap<(resref.to_ascii_lowercase(), ResType), SemanticPayload>` across all entries (ignoring archive entry order, build year/day, reserved words, and data offsets). Contained `2DA`, `GFF`, `SSF`, and `NCS` entries are compared using their respective semantic rules; raw binary types (`TGA`, `TPC`, `MDL`, `WAV`, etc.) are compared byte-for-byte. |
| **`Ssf`** | Equal `strrefs` slot slice across slots `0..28` (treating `0xFFFF_FFFF` as unused). |
| **`Ncs`** | Parsed via `fmt_odyssey::ncs::Ncs::parse`: identical decoded `Instruction` stream (`Op` opcodes, qualifiers, constants, routine indices, and branch targets) or verified VM execution equivalence with clean stack discipline (`Leaving::Clean`). |
