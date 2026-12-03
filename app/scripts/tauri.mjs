// Roda a CLI do Tauri garantindo o cargo no PATH. Um terminal (ou o VS Code) aberto antes da
// instalação do Rust não tem ~/.cargo/bin no PATH e o `tauri dev` falha com "cargo metadata: program not found".
import { spawnSync } from "node:child_process";
import { homedir } from "node:os";
import { delimiter, join } from "node:path";

const cargoBin = join(process.env.CARGO_HOME ?? join(homedir(), ".cargo"), "bin");
const path = process.env.PATH ?? "";
if (!path.toLowerCase().split(delimiter).includes(cargoBin.toLowerCase())) {
  process.env.PATH = cargoBin + delimiter + path;
}
const r = spawnSync("tauri", process.argv.slice(2), { stdio: "inherit", shell: true });
process.exit(r.status ?? 1);
