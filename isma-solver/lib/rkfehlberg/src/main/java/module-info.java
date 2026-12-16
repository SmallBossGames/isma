module isma.isma.intg.lib.isma.intg.lib.rkfehlberg.main {
    requires isma.isma.intg.api.main;
    requires isma.isma.intg.librk.main;
    requires kotlin.stdlib;

    exports ru.nstu.isma.intg.lib.rkfehlberg;

    provides ru.nstu.isma.intg.api.IntegrationMethodFactory with ru.nstu.isma.intg.lib.rkfehlberg.IntegrationMethodFactory;
}
