//! Test-only helpers — mock exports over the Model ABI v1 and a small
//! exchange-format stream parser (unit tests; the integration tests carry
//! their own copy under `tests/support`).

use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

use crate::loader::Exports;

/// Fixture shape: `y = [TIME, x]`, de = 2, ae = 1. The mock rhs is the
/// distinctive `[de: 100, 200 | ae: 300]` (so a DE-only copy or a wrong slot
/// shows up in the values); `initial` writes `[t, 0.5]`.
pub fn exports() -> Exports {
    Exports {
        abi_version,
        y_len,
        de_count,
        ae_count,
        de_code,
        ae_code,
        initial,
        rhs,
        check_transition,
        event_count,
        event,
        event_rule,
    }
}

static RHS_CALLS: AtomicUsize = AtomicUsize::new(0);
static CHECK_TRANSITION_RESULT: AtomicI32 = AtomicI32::new(-1);
static EVENT_VALUE: AtomicUsize = AtomicUsize::new(0); // f64 bits

/// Serialises the tests sharing the mock's global state — `cargo test` runs
/// tests in parallel threads within one process, and the mock counters are
/// process-global (plain `extern "C"` fn pointers carry no instance context).
pub fn lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|error| error.into_inner())
}

/// Resets the call counters / configurable results.
pub fn reset() {
    RHS_CALLS.store(0, Ordering::Relaxed);
    CHECK_TRANSITION_RESULT.store(-1, Ordering::Relaxed);
    EVENT_VALUE.store(0, Ordering::Relaxed);
}

/// The `isma_rhs` calls since the last [`reset`].
pub fn rhs_calls() -> usize {
    RHS_CALLS.load(Ordering::Relaxed)
}

/// Configures the `isma_check_transition` result.
pub fn set_check_transition_result(result: i32) {
    CHECK_TRANSITION_RESULT.store(result, Ordering::Relaxed);
}

/// Configures the `isma_event` value (bit-cast).
pub fn set_event_value(value: f64) {
    EVENT_VALUE.store(value.to_bits() as usize, Ordering::Relaxed);
}

unsafe extern "C" fn abi_version() -> u32 {
    1
}

unsafe extern "C" fn y_len() -> usize {
    2
}

unsafe extern "C" fn de_count() -> usize {
    2
}

unsafe extern "C" fn ae_count() -> usize {
    1
}

static DE_CODES: [&[u8]; 2] = [b"TIME\0", b"x\0"];

unsafe extern "C" fn de_code(index: usize) -> *const std::os::raw::c_char {
    DE_CODES[index].as_ptr() as *const std::os::raw::c_char
}

unsafe extern "C" fn ae_code(_index: usize) -> *const std::os::raw::c_char {
    c"a".as_ptr() as *const std::os::raw::c_char
}

unsafe extern "C" fn initial(t_start: f64, out: *mut f64) {
    let y = unsafe { std::slice::from_raw_parts_mut(out, 2) };
    y[0] = t_start;
    y[1] = 0.5;
}

unsafe extern "C" fn rhs(_y: *const f64, out: *mut f64) {
    RHS_CALLS.fetch_add(1, Ordering::Relaxed);
    let rhs = unsafe { std::slice::from_raw_parts_mut(out, 3) };
    rhs[0] = 100.0;
    rhs[1] = 200.0;
    rhs[2] = 300.0;
}

unsafe extern "C" fn check_transition(_y: *mut f64) -> i32 {
    CHECK_TRANSITION_RESULT.load(Ordering::Relaxed)
}

unsafe extern "C" fn event_count() -> usize {
    1
}

unsafe extern "C" fn event(_index: usize, _y: *const f64) -> f64 {
    f64::from_bits(EVENT_VALUE.load(Ordering::Relaxed) as u64)
}

unsafe extern "C" fn event_rule(_index: usize) -> i32 {
    0
}

/// A `Write` sink shared across clones — the unit tests inspect the bytes
/// the writer flushed.
#[derive(Clone, Default)]
pub struct SharedSink(Rc<RefCell<Vec<u8>>>);

impl SharedSink {
    /// A fresh shared sink.
    pub fn new() -> Self {
        Self::default()
    }

    /// The bytes written so far.
    pub fn bytes(&self) -> Vec<u8> {
        self.0.borrow().clone()
    }
}

impl Write for SharedSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Parses an exchange-format stream — the mirror of the writer
/// (i16 BE count, i16 BE name lengths + UTF-8 names, f64 BE rows).
pub fn parse_stream(bytes: &[u8]) -> Result<(Vec<String>, Vec<Vec<f64>>), String> {
    let mut offset = 0;
    let count = read_u16(bytes, &mut offset)? as usize;
    let mut names = Vec::with_capacity(count);
    for _ in 0..count {
        let len = read_u16(bytes, &mut offset)? as usize;
        let end = offset + len;
        let name = std::str::from_utf8(
            bytes
                .get(offset..end)
                .ok_or_else(|| format!("truncated name at offset {offset}"))?,
        )
        .map_err(|e| format!("invalid UTF-8 name: {e}"))?;
        names.push(name.to_owned());
        offset = end;
    }
    let mut rows = Vec::new();
    while offset < bytes.len() {
        let mut row = Vec::with_capacity(count);
        for column in 0..count {
            let end = offset + 8;
            let value = f64::from_be_bytes(
                bytes
                    .get(offset..end)
                    .ok_or_else(|| {
                        format!("truncated row value at offset {offset} (column {column})")
                    })?
                    .try_into()
                    .expect("8 bytes"),
            );
            row.push(value);
            offset = end;
        }
        rows.push(row);
    }
    Ok((names, rows))
}

fn read_u16(bytes: &[u8], offset: &mut usize) -> Result<u16, String> {
    let end = *offset + 2;
    let value = u16::from_be_bytes(
        bytes
            .get(*offset..end)
            .ok_or_else(|| format!("truncated u16 at offset {offset}"))?
            .try_into()
            .expect("2 bytes"),
    );
    *offset = end;
    Ok(value)
}
