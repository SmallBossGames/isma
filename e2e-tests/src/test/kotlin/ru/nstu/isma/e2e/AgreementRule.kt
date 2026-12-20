package ru.nstu.isma.e2e

import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertTrue
import kotlin.math.abs
import kotlin.math.max

/**
 * The per-column agreement rule shared by both e2e lanes: every final value
 * must sit within `atol + rtol * max(|median|, |value|)` of the per-column
 * median of all finals. The median is robust to a single outlier; the mixed
 * absolute/relative bound covers decaying solutions (values -> ~0, where
 * relative error is meaningless) and oscillatory phase drift (rationale:
 * ModelManifest.kt).
 *
 * One rule, two applications: cross-method agreement (JVM lane; native lane
 * on native streams) and cross-backend agreement (native lane, JVM and
 * native finals pooled per column, labeled "<method> [jvm]" /
 * "<method> [native]").
 */
internal object AgreementRule {
    fun checkPerColumnMedian(
        modelName: String,
        finals: List<Pair<String, Map<String, Double>>>,
        atol: Double,
        rtol: Double,
    ) {
        val columns = finals.flatMap { it.second.keys }.toSortedSet()
        for (column in columns) {
            val values = finals.map { (label, state) ->
                val v = state[column]
                assertNotNull(v, "$label has no column $column")
                label to v!!
            }
            val sorted = values.map { it.second }.sorted()
            val n = sorted.size
            val median = if (n % 2 == 1) sorted[n / 2] else (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
            for ((label, v) in values) {
                val deviation = abs(v - median)
                val bound = atol + rtol * max(abs(median), abs(v))
                assertTrue(
                    deviation <= bound,
                    "model $modelName column $column: method '$label' value $v deviates " +
                        "$deviation from cross-method median $median " +
                        "(bound $atol + $rtol * max(|median|, |value|))",
                )
            }
        }
    }
}