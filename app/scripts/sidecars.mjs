// Compila o mozaik.exe (render em segundo plano) e o mozaik-mcp.exe e os coloca em
// src-tauri/binaries com o sufixo do alvo, como o Tauri exige para "externalBin".
// O instalador os põe ao lado do Mozaik.exe.
import { execSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";

const triple = /host: (\S+)/.exec(execSync("rustc -vV").toString())[1];
execSync("cargo build --release -p mozaik-cli -p mozaik-mcp", { stdio: "inherit", cwd: ".." });
mkdirSync("src-tauri/binaries", { recursive: true });
for (const name of ["mozaik", "mozaik-mcp"]) {
  copyFileSync(`../target/release/${name}.exe`, `src-tauri/binaries/${name}-${triple}.exe`);
}
console.log(`sidecars prontos (${triple})`);
