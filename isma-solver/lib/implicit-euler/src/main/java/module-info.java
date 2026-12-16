module isma.isma.intg.lib.isma.intg.lib.implicit.euler.main {
    requires isma.isma.intg.api.main;
    requires isma.isma.next.integration.library.main;
    requires kotlin.stdlib;

    exports ru.nstu.isma.intg.lib.implicitEuler;

    provides ru.nstu.isma.intg.api.IntegrationMethodFactory with ru.nstu.isma.intg.lib.implicitEuler.IntegrationMethodFactory;
}
