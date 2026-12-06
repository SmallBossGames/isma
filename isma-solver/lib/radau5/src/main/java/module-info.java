module isma.isma.intg.lib.isma.intg.lib.radau5.main {
    requires isma.isma.intg.api.main;
    requires isma.isma.next.integration.library.main;
    requires kotlin.stdlib;

    exports ru.nstu.isma.intg.lib.radau5;

    provides ru.nstu.isma.intg.api.IntegrationMethodFactory with ru.nstu.isma.intg.lib.radau5.IntegrationMethodFactory;
}
