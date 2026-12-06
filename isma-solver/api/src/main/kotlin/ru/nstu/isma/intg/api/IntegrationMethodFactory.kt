package ru.nstu.isma.intg.api

/**
 * Service-provider interface: one factory per integration-method library.
 * Discovered by the runner through `java.util.ServiceLoader`.
 */
interface IntegrationMethodFactory {
    /** The method name the factory creates. */
    val name: String

    /** Creates a fresh method instance (one per simulation run). */
    fun create(): IntegrationMethod
}
