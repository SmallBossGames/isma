module isma.isma.intg.lib.isma.intg.lib.rk31.main {
    requires isma.isma.intg.api.main;
    requires isma.isma.intg.librk.main;
    requires kotlin.stdlib;

    exports ru.nstu.isma.intg.lib.rk31;

    provides ru.nstu.isma.intg.api.IntegrationMethodFactory with ru.nstu.isma.intg.lib.rk31.IntegrationMethodFactory;
}
