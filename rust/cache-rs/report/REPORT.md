## `cache-rs` in Rust

![cache-rs report card](card.svg)

| | |
| --- | --- |
| Unit | `engine/cache.py` (Python) |
| Comparison | exact |
| Recorded cases matched | 3213 / 3213 |
| Speedup, call included | 1.0x slower (geometric mean) |
| Fallback to the original | 0.0% (0 of 3213 recorded cases) |
| Switched on | off |
| End state | bindings: the bindings stay as public API: version and document them |

| Function | Cases | Original per call | Rust per call | Speedup |
| --- | ---: | ---: | ---: | ---: |
| `response_status` | 390 | 414 ns | 395 ns | 1.0x |
| `is_cacheable_status` | 385 | 161 ns | 162 ns | 1.0x slower |
| `strip_uncacheable_headers` | 526 | 143 ns | 146 ns | 1.0x slower |
| `parse_ttl` | 1912 | 301 ns | 310 ns | 1.0x slower |

### Kept in Python

| Export | Where | Reason |
| --- | --- | --- |
| `default_cache_dir` | `engine/cache.py:50` | reads the environment ('os.environ'): the recording would hold this machine's value |
| `ResponseCache` | `engine/cache.py:164` | class: async or generator method 'get_async', public attribute 'disk_enabled', public attribute 'disk_hits', public attribute 'hits', public attribute 'misses', public class attribute 'parse_ttl' |

Measured with `rust-anything report` on AMD EPYC-Genoa Processor, 4 cores, Linux: `diff` replays every recorded case, `bench` times them on both sides as callers call them. Reproduce: `rust-anything diff` and `rust-anything bench` in the crate folder.
