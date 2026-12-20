//! The ISMA exchange-format result writer — port of `ResultWriter`
//! (isma-solver/cli `ResultWriter.kt`).
//!
//! The stream layout (the UI's frozen parse contract):
//!
//! ```text
//! header:  i16 columnCount                 (big-endian, DataOutputStream.writeShort)
//!          per column: i16 nameLen + nameLen UTF-8 bytes
//! rows:    columnCount big-endian f64 per row (DataOutputStream.writeDouble)
//! ```
//!
//! The header is written and flushed before the first row, so a reader
//! learns the column layout immediately. Rows are buffered and flushed as
//! the buffer fills (and on [`ResultWriter::close`]), so a reader consumes
//! rows incrementally — and derives progress from the TIME column — in
//! chunks rather than paying a syscall per row (the JVM
//! `BufferedOutputStream`'s 8 KiB default; `std::io::BufWriter`'s default
//! capacity matches).
//!
//! The underlying writer is flushed but never closed: the caller owns its
//! lifetime (the JVM's "does not close the underlying out").
//!
//! Write failures panic with the I/O error's text — the JVM throws the
//! `IOException` and the runner reports `messageOf(e)` (the exception
//! message); the panic payload carries the same text to the runner's
//! failure path (`simulation-runner: <message>`, exit 1).

use std::io::{BufWriter, Write};

/// Streams simulation result rows to `out` in the ISMA exchange binary
/// format — port of the Kotlin `ResultWriter`.
pub struct ResultWriter<W: Write> {
    out: BufWriter<W>,
}

impl<W: Write> ResultWriter<W> {
    /// Wraps [out] and writes the column header, flushing it before the
    /// first row — port of the Kotlin constructor.
    pub fn new(out: W, column_names: &[String]) -> Self {
        let mut writer = Self {
            out: BufWriter::new(out),
        };
        write_i16(&mut writer.out, column_names.len());
        for name in column_names {
            let bytes = name.as_bytes();
            write_i16(&mut writer.out, bytes.len());
            write_all(&mut writer.out, bytes);
        }
        if let Err(error) = writer.out.flush() {
            panic!("{error}");
        }
        writer
    }

    /// Appends one result row to the buffer; it is flushed as the buffer
    /// fills — port of `write(point)`.
    pub fn write_row(&mut self, row: &[f64]) {
        for value in row {
            write_all(&mut self.out, &value.to_be_bytes());
        }
    }

    /// Flushes any buffered data. Does not close the underlying writer —
    /// port of `close()`.
    pub fn close(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

/// `DataOutputStream.writeShort` — big-endian, truncating to 16 bits (the
/// JVM's `(byte)(v >>> 8), (byte)v` is the same cast).
fn write_i16(out: &mut impl Write, value: usize) {
    write_all(out, &(value as u16).to_be_bytes());
}

fn write_all(out: &mut impl Write, bytes: &[u8]) {
    if let Err(error) = out.write_all(bytes) {
        panic!("{error}");
    }
}

#[cfg(test)]
mod tests {
    use super::ResultWriter;
    use crate::mocks::SharedSink;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    /// The header for columns `["TIME", "x"]`: i16 count 2, then each name
    /// as i16 length + UTF-8 bytes — hand-computed big-endian.
    const HEADER_TIME_X: &[u8] = &[
        0x00, 0x02, // columnCount = 2
        0x00, 0x04, b'T', b'I', b'M', b'E', // "TIME"
        0x00, 0x01, b'x', // "x"
    ];

    #[test]
    fn golden_header_bytes() {
        let sink = SharedSink::new();
        let mut writer = ResultWriter::new(sink.clone(), &names(&["TIME", "x"]));
        // The header is flushed before the first row: the sink already holds
        // exactly the header bytes after construction.
        assert_eq!(sink.bytes(), HEADER_TIME_X);
        writer.close().expect("flush");
        assert_eq!(sink.bytes(), HEADER_TIME_X);
    }

    #[test]
    fn golden_row_bytes() {
        let sink = SharedSink::new();
        let mut writer = ResultWriter::new(sink.clone(), &names(&["TIME", "x"]));
        writer.write_row(&[0.0, 1.5]);
        writer.write_row(&[-2.25, f64::INFINITY]);
        writer.close().expect("flush");

        let mut expected: Vec<u8> = HEADER_TIME_X.to_vec();
        // 0.0 → all zero bits; 1.5 = 0x3FF8000000000000.
        expected.extend_from_slice(&[0x00; 8]);
        expected.extend_from_slice(&[0x3F, 0xF8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        // -2.25 = 0xC002000000000000; +inf = 0x7FF0000000000000.
        expected.extend_from_slice(&[0xC0, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        expected.extend_from_slice(&[0x7F, 0xF0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(sink.bytes(), expected);
    }

    #[test]
    fn header_bytes_precede_first_row_bytes() {
        // The ordering assertion: with rows buffered, the header is still
        // observable on its own before any row exists.
        let sink = SharedSink::new();
        let mut writer = ResultWriter::new(sink.clone(), &names(&["TIME", "x"]));
        let after_header = sink.bytes().len();
        writer.write_row(&[1.0, 2.0]);
        assert_eq!(sink.bytes().len(), after_header); // the row is buffered, not written
        writer.close().expect("flush");
        let bytes = sink.bytes();
        assert_eq!(&bytes[..after_header], HEADER_TIME_X);
        assert_eq!(bytes.len(), after_header + 16);
    }

    #[test]
    fn rows_buffer_until_the_8k_buffer_fills() {
        // The JVM BufferedOutputStream contract: rows are buffered and
        // flushed as the buffer fills — a reader consumes them incrementally
        // without an explicit close.
        let sink = SharedSink::new();
        let mut writer = ResultWriter::new(sink.clone(), &names(&["TIME", "x"]));
        let row = [0.125f64, 0.25f64]; // 16 bytes per row
        for _ in 0..100 {
            writer.write_row(&row); // 1600 bytes — still under 8192
        }
        assert_eq!(sink.bytes().len(), HEADER_TIME_X.len());
        for _ in 0..500 {
            writer.write_row(&row); // 8000 more bytes → past the 8192 buffer
        }
        assert!(
            sink.bytes().len() >= 8192,
            "rows must reach the sink without close once the buffer fills"
        );
        writer.close().expect("flush");
        let expected_rows = 600 * row.len() * 8;
        assert_eq!(sink.bytes().len(), HEADER_TIME_X.len() + expected_rows);
    }

    /// The header for the single column `["TIME"]`.
    const HEADER_TIME: &[u8] = &[0x00, 0x01, 0x00, 0x04, b'T', b'I', b'M', b'E'];

    #[test]
    fn nan_and_negative_zero_keep_their_bits() {
        // DataOutputStream.writeDouble writes the IEEE bits as-is.
        let sink = SharedSink::new();
        let mut writer = ResultWriter::new(sink.clone(), &names(&["TIME"]));
        writer.write_row(&[f64::NAN, -0.0]);
        writer.close().expect("flush");
        let bytes = sink.bytes();
        let row = &bytes[HEADER_TIME.len()..];
        assert_eq!(
            row,
            &[
                0x7F, 0xF8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00
            ]
        );
    }

    #[test]
    fn empty_row_writes_nothing() {
        let sink = SharedSink::new();
        let mut writer = ResultWriter::new(sink.clone(), &names(&["TIME"]));
        writer.write_row(&[]);
        writer.close().expect("flush");
        // One column: i16 count + i16 name length + "TIME".
        assert_eq!(
            sink.bytes(),
            &[0x00, 0x01, 0x00, 0x04, b'T', b'I', b'M', b'E']
        );
    }
}
