import ru.nstu.isma.compiler.hsm.core.HSM;
import ru.nstu.isma.compiler.hsm.core.models.IsmaError;
import ru.nstu.isma.compiler.hsm.core.models.IsmaErrorList;
import ru.nstu.isma.lisma.LismaTranslator;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;

/**
 * Dumps the HSM produced by the Kotlin translator for a LISMA model in the
 * canonical structural format shared with the Rust differential test
 * (`rust/lisma/crates/lisma-translator/src/dump.rs` + `tests/differential.rs`).
 *
 * Usage: java LismaHsmDump <model.lisma>  — prints the dump on stdout;
 * exits 2 (with the diagnostics on stderr) if the model has translation
 * errors (the corpus models must be error-free).
 */
public final class LismaHsmDump {
    public static void main(String[] args) throws Exception {
        String text = Files.readString(Path.of(args[0]), StandardCharsets.UTF_8);
        IsmaErrorList errors = new IsmaErrorList();
        HSM hsm = new LismaTranslator().translate(text, errors);
        if (!errors.isEmpty()) {
            StringBuilder sb = new StringBuilder();
            for (IsmaError error : errors) {
                sb.append(error).append('\n');
            }
            System.err.print(sb);
            System.exit(2);
        }
        System.out.print(new HsmDumper(hsm).dump());
    }

    private LismaHsmDump() {}
}