package ru.nstu.isma.e2e

import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Parser for the ISMA exchange binary format (UI contract):
 *
 * ```
 * header:  short columnCount            (big-endian)
 *          per column: short nameLen + nameLen UTF-8 bytes
 * rows:    columnCount big-endian doubles per row
 * ```
 *
 * Column layout: `TIME`, one `DE_<i>[-<code>]` per differential equation
 * (including the compiler-added `TIME` equation), one `AE_<i>[-<code>]` per
 * algebraic equation, one `f<i>` per differential equation.
 *
 * Streams the rows instead of materializing them: the e2e checks only need
 * the row count and the first/last row, and calibrated models produce up to
 * ~2e6 rows (~100 MB) per run.
 */
class ResultBinary private constructor(
    val columnNames: List<String>,
    val rowCount: Int,
    val firstRow: DoubleArray,
    val lastRow: DoubleArray,
) {
    /** Index of the TIME column (always present, first). */
    val timeColumn: Int = 0

    /** Differential-state columns, excluding the synthetic `DE_<i>-TIME` column. */
    val stateColumns: List<Int> =
        columnNames.indices.filter { i ->
            columnNames[i].startsWith("DE_") && !columnNames[i].endsWith("-TIME")
        }

    fun stateOf(row: DoubleArray): Map<String, Double> =
        stateColumns.associate { columnNames[it] to row[it] }

    companion object {
        /**
         * Parses the header prefix of a possibly-partial stream (the
         * cancellation test reads while the runner is still writing): returns
         * `(headerByteLength, columnCount)`, or null while fewer bytes than
         * the header declares are available; throws [IllegalArgumentException]
         * on a malformed header.
         */
        fun tryParseHeader(bytes: ByteArray): Pair<Int, Int>? {
            if (bytes.size < 2) return null
            val columnCount = shortAt(bytes, 0)
            require(columnCount > 0) { "result header declares $columnCount columns" }
            var pos = 2
            repeat(columnCount) {
                if (bytes.size < pos + 2) return null
                val len = shortAt(bytes, pos)
                require(len >= 0) { "negative column name length" }
                pos += 2
                if (bytes.size < pos + len) return null
                pos += len
            }
            return pos to columnCount
        }

        /** Big-endian signed short at [pos], mirroring [parse]'s encoding. */
        private fun shortAt(bytes: ByteArray, pos: Int): Int =
            (bytes[pos].toInt() shl 8) or (bytes[pos + 1].toInt() and 0xFF)

        /**
         * Parses [bytes]; throws [IllegalArgumentException] on a truncated or
         * malformed stream, and when fewer than 2 rows are present (the e2e
         * checks require at least a start and an end row).
         */
        fun parse(bytes: ByteArray): ResultBinary {
            val buf = ByteBuffer.wrap(bytes).order(ByteOrder.BIG_ENDIAN)
            require(bytes.size >= 2) { "result stream too short for header" }
            val columnCount = buf.short.toInt()
            require(columnCount > 0) { "result header declares $columnCount columns" }
            val names = ArrayList<String>(columnCount)
            repeat(columnCount) {
                val len = buf.short.toInt()
                require(len >= 0) { "negative column name length" }
                val nameBytes = ByteArray(len)
                buf.get(nameBytes)
                names += String(nameBytes, Charsets.UTF_8)
            }
            val rowBytes = columnCount * 8
            val rowCount = buf.remaining() / rowBytes
            require(buf.remaining() % rowBytes == 0) { "trailing partial row in result stream" }
            require(rowCount >= 2) { "result stream has only $rowCount rows" }
            val row = DoubleArray(columnCount)
            fun readRow() {
                for (i in row.indices) row[i] = buf.double
            }
            readRow()
            val firstRow = row.copyOf()
            repeat(rowCount - 1) { readRow() }
            return ResultBinary(names, rowCount, firstRow, row.copyOf())
        }
    }
}