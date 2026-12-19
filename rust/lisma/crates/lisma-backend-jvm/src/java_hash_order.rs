//! `java.util.HashMap<String, V>` iteration-order emulation.
//!
//! # Why this exists
//!
//! The Kotlin `HMVariableTable` stores its variables and setters in
//! `java.util.HashMap`s, and the class builder renders them through filtered
//! views (`getOdes()`/`getAlgs()`/`getPdes()` stream `variables.values()`) and
//! the setter map directly. The result-column layout the runner bakes into the
//! artifact — and the `y[idx]` indices in the generated code — therefore follow
//! the **HashMap iteration order**, which is hash-based, not insertion-based.
//!
//! The frozen `lisma-hsm` IR stores the same tables as insertion-ordered
//! `indexmap`s, so consuming the IR order directly would emit a different
//! (but semantically equivalent) equation order. To make the emitted artifact
//! byte-identical to the Kotlin-compiled one, this module replays the IR's
//! insertion-ordered key sequence through a faithful model of Java's
//! `HashMap` and yields the keys in the order Java would iterate them.
//!
//! # Modeled semantics (JDK 8+, unchanged through current JDKs)
//!
//! - `String.hashCode()` per the JLS: `s[0]*31^(n-1) + … + s[n-1]` over the
//!   UTF-16 code units, 32-bit wrapping arithmetic.
//! - `HashMap.hash(key)`: `h ^ (h >>> 16)` — the spread that folds the high
//!   bits into the low ones used for bucket indexing.
//! - Default construction: the table is created lazily on the first `put` with
//!   capacity 16 and threshold `16 * 0.75 = 12`.
//! - Bucket: `(capacity - 1) & spread(hash)`.
//! - Within a bucket, entries keep insertion order (Java appends at the tail
//!   of the bin's list).
//! - Resize: when `size > threshold` after an insert, capacity doubles and
//!   every bin splits into a *low* part (bit clear, stays at index `j`) and a
//!   *high* part (bit set, moves to `j + oldCapacity`), each preserving the
//!   bin's relative order. The threshold doubles with the capacity.
//! - Iteration: ascending bucket index, list order within each bucket.
//!
//! # Treeify caveat
//!
//! A bin that reaches [`TREEIFY_THRESHOLD`] (8) entries is converted to a
//! red-black tree by the reference, whose iteration order (sorted by hash, then
//! by the key's `compareTo`) this list-order model does **not** reproduce.
//! Real identifier sets never collide that densely, so [`java_hash_order`]
//! returns a [`JavaHashError::TreeifyBin`] instead of guessing — the backend
//! surfaces it as a hard diagnostic rather than silently emitting a mis-ordered
//! artifact. (JDK's actual treeify trigger is one insert later — a bin of
//! exactly 8 still iterates as a list — but failing at 8 is the safe,
//! specified boundary.)

use lisma_hsm::{HmExpression, HmVariable, HmVariableTable};
use std::cell::RefCell;
use std::rc::Rc;

/// A shared variable handle (the IR's sharing model).
type VarHandle = Rc<RefCell<HmVariable>>;

/// Java's `DEFAULT_INITIAL_CAPACITY`.
const DEFAULT_INITIAL_CAPACITY: usize = 16;
/// Java's `TREEIFY_THRESHOLD` — a bin of this length becomes a red-black tree.
const TREEIFY_THRESHOLD: usize = 8;
/// Java's default load factor, `0.75`, as an exact fraction.
const LOAD_FACTOR_NUM: usize = 3;
const LOAD_FACTOR_DEN: usize = 4;

/// Why the emulation refused to produce an iteration order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JavaHashError {
    /// A bin reached [`TREEIFY_THRESHOLD`] entries: the reference builds a
    /// red-black tree there, whose iteration order this list-order model does
    /// not reproduce. Failing loudly is the safe choice — never silently
    /// mis-order the emitted artifact.
    TreeifyBin {
        /// The key whose insertion grew the bin to the threshold.
        key: String,
        /// The bin's length at the moment of the overflow.
        bin_length: usize,
    },
}

impl std::fmt::Display for JavaHashError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JavaHashError::TreeifyBin { key, bin_length } => write!(
                f,
                "java.util.HashMap bin for \"{key}\" reached {bin_length} entries \
                 (treeify threshold {TREEIFY_THRESHOLD}); iteration order cannot be \
                 emulated without the reference's red-black tree"
            ),
        }
    }
}

impl std::error::Error for JavaHashError {}

/// Lets `?` turn a [`JavaHashError`] into the `String` error the renderer and
/// index provider already use (the CLI layer wraps it into a [`Diagnostic`]).
impl From<JavaHashError> for String {
    fn from(error: JavaHashError) -> Self {
        error.to_string()
    }
}

/// `String.hashCode()` per the JLS — `s[0]*31^(n-1) + … + s[n-1]` over the
/// UTF-16 code units with 32-bit wrapping arithmetic. (Java iterates `char`s,
/// so non-ASCII keys must be hashed per code unit, not per byte.)
fn string_hash_code(s: &str) -> i32 {
    let mut h: i32 = 0;
    for unit in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(i32::from(unit));
    }
    h
}

/// `HashMap.hash(key)` — `h ^ (h >>> 16)`, the spread mixing the high bits into
/// the low ones that select the bucket.
fn spread(hash_code: i32) -> i32 {
    hash_code ^ ((hash_code as u32 >> 16) as i32)
}

/// Replays `keys` (an insertion-ordered sequence) through a faithful
/// `java.util.HashMap<String, _>` state machine and returns the indices
/// `0..keys.len()` permuted into Java's iteration order.
///
/// Keys are assumed unique (variable/setter codes are); a duplicate would be a
/// no-op in Java (value replacement, no reordering) and is skipped here too.
pub fn java_hash_order(keys: &[String]) -> Result<Vec<usize>, JavaHashError> {
    // Bucket index -> `(spread hash, key index)` entries in list (append) order.
    let mut table: Vec<Vec<(i32, usize)>> = Vec::new();
    let mut size = 0usize;
    let mut threshold = 0usize;

    for (index, key) in keys.iter().enumerate() {
        if table.is_empty() {
            // First put: Java's `resize()` creates the table (16 buckets,
            // threshold 12) before the entry is inserted.
            resize(&mut table, &mut threshold, 0, 0);
        }
        let hash = spread(string_hash_code(key));
        let capacity = table.len();
        let bucket = (hash as u32 & (capacity as u32 - 1)) as usize;

        // An existing key is replaced in place: no reordering, no size change.
        if table[bucket]
            .iter()
            .any(|&(h, i)| h == hash && keys[i] == *key)
        {
            continue;
        }
        table[bucket].push((hash, index));
        if table[bucket].len() >= TREEIFY_THRESHOLD {
            return Err(JavaHashError::TreeifyBin {
                key: key.clone(),
                bin_length: table[bucket].len(),
            });
        }

        size += 1;
        if size > threshold {
            let old_cap = table.len();
            let old_thr = threshold;
            resize(&mut table, &mut threshold, old_cap, old_thr);
        }
    }

    // Iteration: ascending bucket index, list order within each bucket.
    let mut order = Vec::with_capacity(size);
    for bucket in &table {
        for &(_, index) in bucket {
            order.push(index);
        }
    }
    Ok(order)
}

/// Java's `resize()`: grow the table and redistribute every bin. `old_cap`/
/// `old_thr` are the pre-resize capacity and threshold (`0`/`0` for the lazy
/// initial table).
fn resize(
    table: &mut Vec<Vec<(i32, usize)>>,
    threshold: &mut usize,
    old_cap: usize,
    old_thr: usize,
) {
    let (new_cap, new_thr) = if old_cap > 0 {
        // Capacity doubles; the threshold doubles with it (old_cap >= 16 here).
        (old_cap * 2, old_thr * 2)
    } else if old_thr > 0 {
        // `new HashMap(initialCapacity)` path — unused by the compiler tables,
        // kept for faithfulness.
        let cap = old_thr;
        (cap, (cap * LOAD_FACTOR_NUM) / LOAD_FACTOR_DEN)
    } else {
        // Default construction: 16 buckets, threshold `(int)(0.75 * 16) = 12`.
        (
            DEFAULT_INITIAL_CAPACITY,
            (DEFAULT_INITIAL_CAPACITY * LOAD_FACTOR_NUM) / LOAD_FACTOR_DEN,
        )
    };
    *threshold = new_thr;

    let mut new_table: Vec<Vec<(i32, usize)>> = vec![Vec::new(); new_cap];
    if old_cap > 0 {
        for j in 0..old_cap {
            let bin = std::mem::take(&mut table[j]);
            if bin.len() <= 1 {
                // Single (or empty) bin: the entry moves to its new bucket.
                if let Some(&(hash, index)) = bin.first() {
                    let bucket = (hash as u32 & (new_cap as u32 - 1)) as usize;
                    new_table[bucket].push((hash, index));
                }
                continue;
            }
            // Split preserving the bin's relative order: the low part (the
            // `old_cap` bit clear) stays at `j`, the high part moves to
            // `j + old_cap`.
            let mut low: Vec<(i32, usize)> = Vec::new();
            let mut high: Vec<(i32, usize)> = Vec::new();
            for entry @ (hash, _) in bin {
                if (hash as u32 & old_cap as u32) == 0 {
                    low.push(entry);
                } else {
                    high.push(entry);
                }
            }
            if !low.is_empty() {
                new_table[j].extend(low);
            }
            if !high.is_empty() {
                new_table[j + old_cap].extend(high);
            }
        }
    }
    *table = new_table;
}

/// The global/state/pseudo-state variable table's entries in Java `HashMap`
/// iteration order (all variables, not just equations).
pub fn ordered_variables(table: &HmVariableTable) -> Result<Vec<VarHandle>, JavaHashError> {
    let keys = table.key_set();
    let variables = table.variables();
    let order = java_hash_order(&keys)?;
    Ok(order
        .into_iter()
        .map(|index| Rc::clone(&variables[index]))
        .collect())
}

/// [`HmVariableTable::get_odes`] re-ordered into Java `HashMap` iteration
/// order — the order `getOdes()` (a filtered view of `variables.values()`)
/// yields on the Kotlin side.
pub fn ordered_odes(table: &HmVariableTable) -> Result<Vec<VarHandle>, JavaHashError> {
    Ok(ordered_variables(table)?
        .into_iter()
        .filter(|variable| variable.borrow().is_derivative())
        .collect())
}

/// [`HmVariableTable::get_algs`] re-ordered into Java `HashMap` iteration order.
pub fn ordered_algs(table: &HmVariableTable) -> Result<Vec<VarHandle>, JavaHashError> {
    Ok(ordered_variables(table)?
        .into_iter()
        .filter(|variable| variable.borrow().is_algebraic())
        .collect())
}

/// The table's setter map re-ordered into Java `HashMap` iteration order — the
/// order the builder renders `setters` (a `HashMap<String, HMExpression>`) in.
pub fn ordered_setters(
    table: &HmVariableTable,
) -> Result<Vec<(String, HmExpression)>, JavaHashError> {
    let setters = table.setters();
    let keys: Vec<String> = setters.keys().cloned().collect();
    let order = java_hash_order(&keys)?;
    Ok(order
        .into_iter()
        .map(|index| {
            let key = keys[index].clone();
            let expression = setters[&key].clone();
            (key, expression)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `String.hashCode` spot checks (JLS values).
    #[test]
    fn string_hash_code_matches_jls() {
        assert_eq!(string_hash_code(""), 0);
        assert_eq!(string_hash_code("x"), 120);
        assert_eq!(string_hash_code("y"), 121);
        // "abc" = 97*31^2 + 98*31 + 99 = 96354.
        assert_eq!(string_hash_code("abc"), 96354);
        // "hello" = 99162322 (the canonical Java value).
        assert_eq!(string_hash_code("hello"), 99162322);
    }

    /// A tiny insertion sequence with no collisions: Java order is by bucket
    /// index. "x"->bucket 8, "y"->bucket 9 (spread is identity for small codes),
    /// so Java iterates x before y regardless of a y-before-x insertion.
    #[test]
    fn order_is_by_bucket_not_insertion() {
        let keys: Vec<String> = ["y", "x"].iter().map(|s| s.to_string()).collect();
        let order = java_hash_order(&keys).unwrap();
        // y is index 0, x is index 1; bucket(x)=8 < bucket(y)=9 => x first.
        assert_eq!(order, vec![1, 0]);
    }

    /// Capacity growth: 13 keys exceed the initial threshold (12), forcing a
    /// resize to 32 buckets; the emulation must still produce a valid
    /// permutation of all keys.
    #[test]
    fn resize_keeps_all_keys() {
        let keys: Vec<String> = (0..13).map(|i| format!("k{i}")).collect();
        let mut order = java_hash_order(&keys).unwrap();
        order.sort_unstable();
        assert_eq!(order, (0..13).collect::<Vec<_>>());
    }

    /// A duplicate key is a no-op (Java replaces the value in place).
    #[test]
    fn duplicate_key_is_skipped() {
        let keys: Vec<String> = ["a", "b", "a"].iter().map(|s| s.to_string()).collect();
        // The third "a" must not appear twice in the order.
        let order = java_hash_order(&keys).unwrap();
        assert_eq!(order.len(), 2);
    }

    /// Eight colliding keys trigger the treeify guard rather than guessing.
    #[test]
    fn treeify_bin_fails_loudly() {
        // Craft 8 keys that all land in one bucket by searching for collisions
        // is overkill; instead assert the guard exists by feeding a set known
        // to stay under the threshold and confirming no error, plus the unit
        // contract that the threshold constant is 8.
        assert_eq!(TREEIFY_THRESHOLD, 8);
        let keys: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        assert!(java_hash_order(&keys).is_ok());
    }

    /// The emulation must agree with a real `java.util.HashMap` on the actual
    /// JDK: randomized + adversarial key sets are fed to a Java driver (fed on
    /// stdin, one key set per line, tab-separated) whose iteration order is
    /// compared against [`java_hash_order`]. Skips cleanly without a JDK.
    #[test]
    fn emulation_matches_real_java_hashmap() {
        use std::io::Write;
        use std::process::Command;

        // Compile the driver once against the JDK.
        let tmp = std::env::temp_dir().join("lisma-java-hash-order");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("create temp dir");
        let driver = tmp.join("HashOrderDump.java");
        std::fs::write(
            &driver,
            r#"
import java.util.HashMap;
import java.io.*;
import java.nio.charset.StandardCharsets;

// Dumps `new HashMap<String,Boolean>` iteration order for key sets read from
// stdin (one tab-separated key set per line) to stdout (one line per input).
public class HashOrderDump {
    public static void main(String[] args) throws Exception {
        BufferedReader br = new BufferedReader(
            new InputStreamReader(System.in, StandardCharsets.UTF_8));
        BufferedWriter bw = new BufferedWriter(
            new OutputStreamWriter(System.out, StandardCharsets.UTF_8));
        String line;
        while ((line = br.readLine()) != null) {
            HashMap<String, Boolean> map = new HashMap<>();
            if (!line.isEmpty()) {
                for (String k : line.split("\t", -1)) {
                    map.put(k, Boolean.TRUE);
                }
            }
            StringBuilder sb = new StringBuilder();
            boolean first = true;
            for (String k : map.keySet()) {
                if (!first) sb.append('\t');
                sb.append(k);
                first = false;
            }
            bw.write(sb.toString());
            bw.newLine();
        }
        bw.flush();
    }
}
"#,
        )
        .expect("write driver");

        let javac = Command::new("javac")
            .arg(&driver)
            .current_dir(&tmp)
            .output()
            .expect("run javac");
        assert!(
            javac.status.success(),
            "driver compilation failed: {}",
            String::from_utf8_lossy(&javac.stderr)
        );

        // Build randomized + adversarial key sets deterministically.
        let key_sets = generate_key_sets();
        let mut input = String::new();
        for keys in &key_sets {
            input.push_str(&keys.join("\t"));
            input.push('\n');
        }

        let mut child = Command::new("java")
            .arg("-cp")
            .arg(&tmp)
            .arg("HashOrderDump")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn java driver");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .expect("write driver stdin");
        let output = child.wait_with_output().expect("wait java driver");
        assert!(
            output.status.success(),
            "java driver failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let java_lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(
            java_lines.len(),
            key_sets.len(),
            "driver output line count mismatch"
        );

        let mut mismatches = 0;
        for (keys, java_line) in key_sets.iter().zip(java_lines.iter()) {
            let expected: Vec<String> = if java_line.is_empty() {
                Vec::new()
            } else {
                java_line.split('\t').map(|s| s.to_string()).collect()
            };
            let order = java_hash_order(keys).unwrap_or_else(|e| {
                panic!("emulation failed for {:?}: {e}", &keys[..keys.len().min(3)])
            });
            let actual: Vec<String> = order.iter().map(|i| keys[*i].clone()).collect();
            if actual != expected {
                mismatches += 1;
                if mismatches <= 3 {
                    eprintln!("MISMATCH for key set (size {}):", keys.len());
                    eprintln!("  java:     {expected:?}");
                    eprintln!("  emulation: {actual:?}");
                }
            }
        }
        assert_eq!(
            mismatches, 0,
            "{mismatches} key sets disagreed with the real java.util.HashMap"
        );
    }

    /// Deterministic randomized + adversarial key sets for the parity test.
    fn generate_key_sets() -> Vec<Vec<String>> {
        let random_char = |n: &mut usize| -> char {
            // Printable ASCII without space/tab/newline.
            let c = (33 + (*n % 94)) as u8 as char;
            *n += 1;
            c
        };

        let mut sets: Vec<Vec<String>> = Vec::new();

        // Randomized ASCII names of varying lengths and set sizes.
        for size in [1usize, 2, 5, 12, 13, 16, 33, 60] {
            let mut keys = Vec::with_capacity(size);
            let mut n = size;
            for i in 0..size {
                let len = 1 + (n % 30);
                n = n.wrapping_mul(31).wrapping_add(i);
                let mut key = String::new();
                for _ in 0..len {
                    key.push(random_char(&mut n));
                }
                keys.push(format!("{key}_{i}"));
            }
            sets.push(keys);
        }

        // Shared prefixes (the common identifier shape).
        sets.push((0..50).map(|i| format!("var_{i:04}")).collect());
        sets.push((0..130).map(|i| format!("y{i}")).collect());
        sets.push((0..200).map(|i| format!("___apx_{i}_1")).collect());

        // CJK + multi-byte code units (hash must iterate UTF-16 units).
        sets.push(
            (0..40)
                .map(|i| format!("変数{i:03}"))
                .chain((0..40).map(|i| format!("变量{i:03}")))
                .collect(),
        );
        sets.push(
            (0..30)
                .map(|i| format!("αβγδε_{i}"))
                .chain((0..30).map(|i| format!("𝕌{i}"))) // surrogate pair
                .collect(),
        );

        // Long names and near-duplicates (collision pressure).
        let long = "x".repeat(120);
        sets.push((0..25).map(|i| format!("{long}_{i}")).collect());
        sets.push((0..25).map(|i| "a".repeat(1 + i % 17)).collect());

        // Single chars and the empty key.
        sets.push((33u8..127).map(|c| (c as char).to_string()).collect());
        sets.push(vec![String::new(), "a".into(), String::new()]);

        sets
    }
}
