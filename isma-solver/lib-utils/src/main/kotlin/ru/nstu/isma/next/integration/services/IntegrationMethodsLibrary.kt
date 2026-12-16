package ru.nstu.isma.next.integration.services

import ru.nstu.isma.intg.api.IntegrationMethodFactory

class IntegrationMethodsLibrary(methods: Iterable<IntegrationMethodFactory>) {
    private val methods = methods.associateBy { it.name }.toMap()

    fun getIntegrationMethod(name: String): IntegrationMethodFactory =
        methods[name] ?: throw IllegalArgumentException("Unknown integration method: $name")

    fun getIntegrationMethodNames(): List<String> = methods.keys.sorted()
}
