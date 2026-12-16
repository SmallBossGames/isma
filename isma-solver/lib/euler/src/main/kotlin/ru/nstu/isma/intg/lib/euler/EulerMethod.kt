package ru.nstu.isma.intg.lib.euler

import ru.nstu.isma.intg.api.IntegrationMethod
import ru.nstu.isma.intg.api.IntegrationMethodFactory
import ru.nstu.isma.intg.rk.RkMethod
import ru.nstu.isma.intg.rk.RkTableau

class IntegrationMethodFactory : IntegrationMethodFactory {
    override val name = "Euler"

    override fun create(): IntegrationMethod = EulerMethod()
}

/**
 * Forward Euler method with an embedded error estimate
 * (e = 0.5 * h * (f(t+h, y+h*f) - f(t, y))) and step-size control.
 */
class EulerMethod : RkMethod() {
    override val name = "Euler"

    override val tableau = RkTableau(
        c = doubleArrayOf(0.0, 1.0),
        a = arrayOf(
            doubleArrayOf(0.0),
            doubleArrayOf(1.0, 0.0),
        ),
        b = doubleArrayOf(1.0, 0.0),
        bError = doubleArrayOf(-0.5, 0.5),
        order = 1,
    )
}
