package ru.nstu.isma.intg.api

/** An event function g(t, y); a zero crossing marks an event. */
fun interface EventFunction {
    fun value(t: Double, y: DoubleArray): Double
}
