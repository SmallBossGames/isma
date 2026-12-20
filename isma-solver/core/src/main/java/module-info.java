module isma.isma.intg.core.main {
    exports ru.nstu.isma.intg.core.simulation;

    requires kotlin.stdlib;

    requires isma.isma.intg.api.main;
    requires transitive isma.lisma.runtime;
}
