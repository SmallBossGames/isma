module isma.isma.intg.lib.isma.intg.lib.rkmerson.main {
    requires isma.isma.intg.api.main;
    requires isma.isma.intg.librk.main;
    requires kotlin.stdlib;

    exports ru.nstu.isma.intg.lib.rkmerson;

    provides ru.nstu.isma.intg.api.IntegrationMethodFactory with ru.nstu.isma.intg.lib.rkmerson.IntegrationMethodFactory;
}
