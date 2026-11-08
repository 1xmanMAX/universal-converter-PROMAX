// **El puente a MPXJ** (Universal Converter PROMAX): lee cualquier cronograma que conozca MPXJ
// (.mpp / .mpt de MS Project 98–2024, .mpx, MSPDI, Primavera, Planner, GanttProject...) y lo
// escribe en MS Project XML (MSPDI), que el lector propio en Rust (`ucx-proyecto`) ya sabe leer.
//
// Uso (Java 11+ ejecuta un único fuente sin compilar):
//   java -cp "lib/*" ConvertirMpp.java entrada.mpp salida.xml
// o, compilado:
//   javac -cp "lib/*" ConvertirMpp.java && java -cp "lib/*:." ConvertirMpp entrada.mpp salida.xml
//
// Código de salida: 0 bien; 2 uso; 3 no se pudo leer (el motivo va en stderr); 4 con contraseña.
// MPXJ es LGPL-2.1 (github.com/joniles/mpxj): se usa tal cual, sin modificarlo.

import java.io.File;

import org.mpxj.ProjectFile;
import org.mpxj.mspdi.MSPDIWriter;
import org.mpxj.reader.UniversalProjectReader;

public class ConvertirMpp {
    public static void main(String[] args) {
        if (args.length != 2) {
            System.err.println("Uso: ConvertirMpp <entrada.mpp> <salida.xml>");
            System.exit(2);
        }
        try {
            UniversalProjectReader lector = new UniversalProjectReader();
            ProjectFile proyecto = lector.read(new File(args[0]));
            if (proyecto == null) {
                System.err.println("MPXJ no reconoce el formato del archivo");
                System.exit(3);
            }
            MSPDIWriter escritor = new MSPDIWriter();
            escritor.write(proyecto, new File(args[1]));
            System.exit(0);
        } catch (Throwable e) {
            String m = String.valueOf(e.getMessage());
            System.err.println(e.getClass().getSimpleName() + ": " + m);
            if (m.toLowerCase().contains("password")) System.exit(4);
            System.exit(3);
        }
    }
}
