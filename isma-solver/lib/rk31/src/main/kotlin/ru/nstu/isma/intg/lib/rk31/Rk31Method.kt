package ru.nstu.isma.intg.lib.rk31

import ru.nstu.isma.intg.api.IntegrationMethod
import ru.nstu.isma.intg.api.IntegrationMethodFactory
import ru.nstu.isma.intg.rk.RkMethod
import ru.nstu.isma.intg.rk.RkTableau

class IntegrationMethodFactory : IntegrationMethodFactory {
    override val name = "Runge-Kutta 3-1"

    override fun create(): IntegrationMethod = Rk31Method()
}

/** 4-stage 3rd-order Runge-Kutta method with an embedded error estimate. */
class Rk31Method : RkMethod() {
    override val name = "Runge-Kutta 3-1"

    override val tableau = RkTableau(
        c = doubleArrayOf(0.0, 2.0 / 3.0, 1.0, 7.0 / 8.0),
        a = arrayOf(
            doubleArrayOf(0.0),
            doubleArrayOf(2.0 / 3.0, 0.0),
            doubleArrayOf(11.0 / 8.0, -3.0 / 8.0, 0.0),
            doubleArrayOf(1351.0 / 1024.0, -525.0 / 1024.0, 35.0 / 512.0, 0.0),
        ),
        b = doubleArrayOf(17.0 / 84.0, 27.0 / 20.0, 2.0 / 3.0, -128.0 / 105.0),
        bError = doubleArrayOf(-1.0 / 21.0, 3.0 / 5.0, 2.0 / 3.0, -128.0 / 105.0),
        order = 3,
    )
}
