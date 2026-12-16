module isma.isma.intg.lib.isma.intg.lib.rk23.main {
    requires isma.isma.intg.api.main;
    requires isma.isma.intg.librk.main;
    requires isma.isma.next.integration.library.main;
    requires kotlin.stdlib;

    exports ru.nstu.isma.intg.lib.rk23;

    provides ru.nstu.isma.intg.api.IntegrationMethodFactory with ru.nstu.isma.intg.lib.rk23.IntegrationMethodFactory;
}
