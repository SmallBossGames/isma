module isma.isma.intg.lib.isma.intg.lib.euler.main {
    requires isma.isma.intg.api.main;
    requires isma.isma.intg.librk.main;
    requires kotlin.stdlib;

    exports ru.nstu.isma.intg.lib.euler;

    provides ru.nstu.isma.intg.api.IntegrationMethodFactory with ru.nstu.isma.intg.lib.euler.IntegrationMethodFactory;
}
