package ru.nstu.isma.intg.api

/** Optional features an [IntegrationMethod] may expose to the simulation runner. */
enum class MethodFeature {
    /** The method adapts its step size to keep the local error under the target accuracy. */
    ACCURACY_CONTROL,

    /** The method limits its step size by a stability bound of the method. */
    STABILITY_CONTROL,

    /** The method detects event-function zero crossings within a step. */
    EVENT_DETECTION,
}
