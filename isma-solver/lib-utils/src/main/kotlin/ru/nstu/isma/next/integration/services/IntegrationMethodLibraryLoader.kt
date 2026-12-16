package ru.nstu.isma.next.integration.services

import ru.nstu.isma.intg.api.IntegrationMethodFactory
import java.util.*

class IntegrationMethodLibraryLoader {
    companion object {
        @JvmStatic
        fun load(): IntegrationMethodsLibrary {
            val methods = ServiceLoader.load(IntegrationMethodFactory::class.java)
            return IntegrationMethodsLibrary(methods)
        }
    }
}
