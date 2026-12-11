# Testing without a backend

`Cad.mock(dir)` returns a `Cad` that answers every query from JSON files in a
directory. It has the same methods and returns the same types as a loaded
`Cad`, and it needs no authentication or network, so tests can run anywhere.

```python
cad = Cad.mock("testdata/cad")                             # Python
```

```go
cad, err := cadlib.Mock("testdata/cad")                    // Go
```

```rust
let cad = Cad::mock("testdata/cad")?;                      // Rust
```

## The directory

Each query reads one file, named after its Python and Rust method:

| Python and Rust             | Go                       | File                             |
| --------------------------- | ------------------------ | -------------------------------- |
| `volume`                    | `Volume`                 | `volume.json`                    |
| `bounding_box`              | `BoundingBox`            | `bounding_box.json`              |
| `center_of_gravity`         | `CenterOfGravity`        | `center_of_gravity.json`         |
| `detect_enclosure`          | `DetectEnclosure`        | `detect_enclosure.json`          |
| `detect_common_rotation`    | `DetectCommonRotation`   | `detect_common_rotation.json`    |
| `colors`                    | `Colors`                 | `colors.json`                    |
| `material_points`           | `MaterialPoints`         | `material_points.json`           |
| `planar_patch_primitives`   | `PlanarPatchPrimitives`  | `planar_patch_primitives.json`   |
| `model_metrics`             | `ModelMetrics`           | `model_metrics.json`             |
| `entities`                  | `Entities`               | `entities.json`                  |
| `tessellate`                | `Tessellate`             | `tessellate.json`                |
| `tessellate_faces`          | `TessellateFaces`        | `tessellate_faces.json`          |
| `generate_comfort_map_disc` | `GenerateComfortMapDisc` | `generate_comfort_map_disc.json` |

Only the files for the queries your test runs need to exist. Files are read
when the query runs, so editing one takes effect on the next call.

## Entries

A file holds a list of entries. Each entry gives the `parameters` it answers
and either the `response` to return or the `error` to raise:

```json
[
  {
    "parameters": { "entityIds": ["B1_TE5"] },
    "response": { "total": 0.5, "volumes": { "B1_TE5": 0.5 } }
  },
  {
    "parameters": { "entityIds": ["B1_TE404"] },
    "error": { "errorCode": "invalid-parameters", "errorDetails": { "entities": ["B1_TE404"] } }
  },
  {
    "response": { "total": 0.0, "volumes": {} }
  }
]
```

A query returns the first entry whose `parameters` equal its own:

- `"parameters": {...}` answers a call with those parameters. Optional fields
  you leave out count as unset, and numbers compare by value, so `1` equals
  `1.0`. Required fields have to be given.
- `"parameters": null` answers a call made without parameters.
- An entry with no `parameters` key answers any call that no other entry
  matches. Use it for queries whose parameters your test does not care about,
  such as `entities` or `colors`.

Parameters are compared as the query sends them. Where a query fills in a
default, a call that leaves it out and a call that gives it match the same
entries.

An `error` entry raises the same expected error the real query would:
`CadExpectedError` in Python and Go, `CadLibError::Expected` in Rust, with
`errorCode` as its error code and `errorDetails` as its details.

A call that no entry matches fails with an unexpected error naming the file and
the parameters of the call, so a missing entry is easy to add.

## Queries that write STL files

`tessellate`, `tessellate_faces` and `generate_comfort_map_disc` write STL
files into the directory you pass them. Their entries take a `files` key, a
directory relative to the mock directory. The `.stl` files in it are copied
into the destination directory, other files are skipped:

```json
[
  {
    "response": { "numBodies": 1 },
    "files": "tessellate/default"
  }
]
```

Without `files`, the destination directory is created and left empty.

## Spelling parameters and responses

`parameters` and `response` are the JSON the library itself uses, and field
spellings vary between types (`entityIds` in `VolumeParameters`,
`number_of_triangles` in `GenerateComfortMapDiscResponse`). Rather than guess,
serialize a real object:

- Python: `params.model_dump_json(by_alias=True)`
- Go: `json.Marshal(params)`
- Rust: `serde_json::to_string(&params)`

To capture responses from a real model, record them, as described next.

## Recording responses

Instead of writing entries by hand, record them once from a real model and
replay them from then on.

`recording(dir)` on a loaded `Cad` returns a new `Cad`. It runs every query
against the backend as usual and also writes each outcome into `dir`, in the
format above, ready for `mock` to replay:

```python
cad = Cad.load(entry).recording("testdata/cad")            # Python
```

```go
cad, err := loaded.Recording("testdata/cad")               // Go
```

```rust
let cad = Cad::load(&entry)?.recording("testdata/cad")?;   // Rust
```

Recording needs the same authentication as any loaded `Cad`; replaying with
`mock` needs none.

### What gets recorded

Each call writes one entry into `<query>.json`. A `volume` call, for example,
records:

```json
[
  {
    "parameters": { "unit": "m", "entityIds": ["B1_TE5"] },
    "response": { "total": 0.5, "volumes": { "B1_TE5": 0.5 } }
  }
]
```

| Key          | Holds                                                                                                                  |
| ------------ | ---------------------------------------------------------------------------------------------------------------------- |
| `parameters` | The parameters the query sent, with the defaults it fills in and the fields you cannot set, such as `unit` above.      |
| `response`   | The response as the backend sent it, less the id of the object the backend stores STL files under, which mocks ignore. |
| `error`      | The expected error the query raised, in place of a `response`.                                                         |
| `files`      | For queries that write STL files: `<query>/<n>`, the directory the files are copied into.                              |

Errors that say nothing about the model, such as a network failure or a
missing auth token, are not recorded.

### Recording again

Recording a call again replaces the entry with the same parameters and reuses
its files directory, so re-recording leaves no stale files behind. Entries for
other parameters, hand-written ones included, are kept as they are.

### Good to know

- `dir` is created if it does not exist.
- `<query>.json` is rewritten with two-space indentation, so a hand-written
  file is reformatted the first time a call is recorded into it.
- `recording` leaves the `Cad` it is called on unchanged. In Go, close both.
- Calling `recording` on a mocked `Cad` fails with an unexpected error.
- Record into one directory from one thread at a time. Recordings into the
  same directory from parallel tests or processes can overwrite each other's
  entries.
- A call's STL files are saved into a new directory and swapped in once they
  all are, so a failed download leaves the previous entry and its files as
  they were.
