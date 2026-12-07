## `decode-rs` in Rust

![decode-rs report card](card.svg)

| | |
| --- | --- |
| Unit | `engine/codec.py` (Python) |
| Comparison | exact |
| Recorded cases matched | 559 / 559 |
| Speedup, call included | 1.0x (geometric mean) |
| Fallback to the original | 0.0% (0 of 559 recorded cases) |
| Switched on | off |
| End state | not chosen |

| Function | Cases | Original per call | Rust per call | Speedup |
| --- | ---: | ---: | ---: | ---: |
| `decode` | 559 | 1.9 µs | 1.8 µs | 1.0x |

### Kept in Python

| Export | Where | Reason |
| --- | --- | --- |
| `supported_encodings` | `engine/codec.py:33` | not hot in the profiled run; 'go' ports one function |
| `has_brotli` | `engine/codec.py:43` | not hot in the profiled run; 'go' ports one function |
| `has_zstd` | `engine/codec.py:47` | not hot in the profiled run; 'go' ports one function |

Measured with `rust-anything report` on AMD EPYC-Genoa Processor, 4 cores, Linux: `diff` replays every recorded case, `bench` times them on both sides as callers call them. Reproduce: `rust-anything diff` and `rust-anything bench` in the crate folder.
