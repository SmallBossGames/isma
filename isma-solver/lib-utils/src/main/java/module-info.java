module isma.isma.next.integration.library.main {
    requires kotlin.stdlib;
    requires isma.isma.intg.api.main;

    exports ru.nstu.isma.next.integration.services;
    exports ru.nstu.isma.intg.utils.numerics;

    uses ru.nstu.isma.intg.api.IntegrationMethodFactory;
}
