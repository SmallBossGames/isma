module isma.isma.intg.core.main {
    exports ru.nstu.isma.intg.core.simulation;

    requires org.jetbrains.annotations;
    requires kotlin.stdlib;

    requires isma.isma.intg.api.main;
    requires transitive isma.lisma.runtime;
}
