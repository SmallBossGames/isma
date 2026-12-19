//! `java.util.HashMap<String, V>` iteration-order emulation — the FDM
//! converter's copy of the backend's canonical module.
//!
//! # Why this exists
//!
//! The Kotlin `FDMConverter.preparePhase` iterates `vT.keySet()`, and
//! hsm-core's `HMVariableTable` stores its variables in a `java.util.HashMap`
//! — so the collection order of `approximatedVariables` is **hash-based, not
//! declaration-based**. That order fixes which `___apx` name component belongs
//! to which spatial variable (and which grid axis the odometer counts
//! fastest), so consuming the insertion-ordered IR key sequence directly would
//! transpose the grid for models whose spatial variables are declared in a
//! different order than the reference's `HashMap` happens to iterate them in
//! (the corpus `ozone` declares `z` before `x`; the reference iterates `x`
//! before `z`).
//!
//! The frozen `lisma-hsm` IR stores the table as an insertion-ordered
//! `indexmap`, so this module replays the IR's key sequence through a faithful
//! model of Java's `HashMap` and yields the keys in the order Java would
//! iterate them — making the conversion independent of the model's declaration
//! order and identical to the Kotlin reference for any declaration order.
//!
//! This is a **replica** of `lisma-backend-jvm`'s canonical `java_hash_order`
//! module (the crates cannot share it: `lisma-fdm` must not depend on the
//! backend, and `lisma-hsm` is frozen). Keep the two in sync — the modeled
//! semantics are identical:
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
//! returns a [`JavaHashError::TreeifyBin`] instead of guessing — the converter
//! surfaces it as a [`crate::Diagnostic`] rather than silently mis-ordering
//! the grid. (JDK's actual treeify trigger is one insert later — a bin of
//! exactly 8 still iterates as a list — but failing at 8 is the safe,
//! specified boundary.)

/// Java's `DEFAULT_INITIAL_CAPACITY`.
const DEFAULT_INITIAL_CAPACITY: usize = 16;
/// Java's `TREEIFY_THRESHOLD` — a bin of this length becomes a red-black tree.
const TREEIFY_THRESHOLD: usize = 8;
/// Java's default load factor, `0.75`, as an exact fraction.
const LOAD_FACTOR_NUM: usize = 3;
const LOAD_FACTOR_DEN: usize = 4;

/// Why the emulation refused to produce an iteration order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum JavaHashError {
    /// A bin reached [`TREEIFY_THRESHOLD`] entries: the reference builds a
    /// red-black tree there, whose iteration order this list-order model does
    /// not reproduce. Failing loudly is the safe choice — never silently
    /// mis-order the grid.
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
/// Keys are assumed unique (variable codes are); a duplicate would be a no-op
/// in Java (value replacement, no reordering) and is skipped here too.
pub(crate) fn java_hash_order(keys: &[String]) -> Result<Vec<usize>, JavaHashError> {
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
