# Mozaik

O Mozaik monta vídeos de apresentação (fotos, colagens, telas de texto, vídeos e música) a partir de uma pasta de material. Serve, por exemplo, para a retrospectiva de uma escola, de um evento ou de uma família. Você pode usar o app no Windows, a linha de comando ou o Claude, pelo servidor MCP.

Todos editam o mesmo arquivo de projeto, `*.mzk`. Por dentro ele é JSON puro: dá para abrir em qualquer editor e versionar no git. O vídeo é renderizado pelo ffmpeg, com cache: se você alterar um cartão, só o que depende dele é refeito.

## Download

O instalador do Windows está na página de [Releases](https://github.com/LamersV/Mozaik/releases). Ele instala só para o seu usuário, sem pedir administrador, e associa os arquivos `.mzk` ao app.

O instalador não é assinado. Se o Windows mostrar "O Windows protegeu o computador", clique em **Mais informações** e depois em **Executar assim mesmo**.

Para renderizar, o Mozaik precisa do ffmpeg e do ffprobe no PATH (por exemplo, `winget install Gyan.FFmpeg`). Também é possível indicar o `ffmpeg.exe` na variável `MOZAIK_FFMPEG`.

## Estrutura

| Pasta | O que é |
|---|---|
| `crates/core` | Motor em Rust. Faz o modelo do projeto, o plano de tempos, as telas (texto, colagem, foto), o render com ffmpeg, a importação de pastas, os jobs, a revisão (QA) e as prévias. |
| `crates/cli` | O comando `mozaik`. Também executa os renders em segundo plano. |
| `crates/mcp` | O servidor `mozaik-mcp` (stdio), usado pelo Claude. |
| `app/` | O app Tauri 2: backend em `app/src-tauri` e interface em Vue 3 + TypeScript + Zod. |
| `schema/` | O JSON Schema do projeto, gerado a partir do Rust. |
| `examples/` | Uma receita de exemplo para importar pastas. |

## Requisitos para compilar

- Windows 10 ou 11. Por enquanto o Mozaik só roda no Windows.
- Rust (stable) e Node 20+.
- ffmpeg e ffprobe, como na seção Download. A instalação pelo WinGet é detectada sozinha.
- WebView2, que já vem no Windows 11.
- Opcional: uma placa NVIDIA. O Mozaik usa NVENC quando ela existe e cai para x264 quando não.

## Compilar e rodar

```powershell
# CLI e MCP
cargo build --release -p mozaik-cli -p mozaik-mcp

# App em desenvolvimento (recarrega a interface ao salvar)
cd app
npm install
npm run tauri dev

# App final + instalador NSIS (em target/release/bundle/nsis)
npm run tauri build
```

O render roda num processo separado (`mozaik.exe render --job ...`). Por isso, mesmo que você feche o app ou o Claude, o render continua.

O comando `npm run sidecars` compila o `mozaik.exe` e o `mozaik-mcp.exe` e os copia para `app/src-tauri/binaries`. Os comandos `tauri dev` e `tauri build` já o executam antes. O comando `npm run tauri` também coloca o `~/.cargo/bin` no PATH, para funcionar num terminal aberto antes da instalação do Rust.

O app procura o `mozaik.exe` ao lado do próprio executável e depois em `target/release`. Se ele estiver em outro lugar, use a variável `MOZAIK_CLI`.

## Instalador

O comando `npm run tauri build` gera `target/release/bundle/nsis/Mozaik_<versão>_x64-setup.exe`. O instalador:

- é em português e instala só para o usuário atual (em `%LOCALAPPDATA%\Mozaik`), sem pedir administrador;
- instala o app (`mozaik-app.exe`), o `mozaik.exe` (CLI e renders) e o `mozaik-mcp.exe`. O app não se chama `Mozaik.exe` porque o Windows não diferencia maiúsculas e o nome colidiria com o `mozaik.exe`;
- cria o atalho "Mozaik" no Menu Iniciar (e, se você marcar no fim da instalação, na Área de Trabalho) e registra o desinstalador em Configurações > Aplicativos;
- associa a extensão `.mzk` ao Mozaik, com um ícone próprio de documento (gerado por `app/scripts/make_doc_icon.py`).

Também aceita instalação silenciosa: `Mozaik_<versão>_x64-setup.exe /S`.

Com o duplo clique num `.mzk`, o projeto abre no Mozaik. Se o app já estiver aberto, o arquivo vai para a janela existente; não abre uma segunda janela. Se houver alterações não salvas, o app pergunta antes de trocar de projeto.

## Fluxo de uso

1. Crie o projeto com **Novo da pasta…** (no app), `mozaik build <pasta>` (na CLI) ou `project_build` (pelo Claude).
   - Cada item numerado vira uma seção, em ordem: `ETAPA 0.png`, `ETAPA 2.docx`, `ETAPA 3/`... Também valem `PARTE`, `CENA`, `SEÇÃO` ou simplesmente um número no nome.
   - Pastas de imagens viram fotos, ou colagens quando há muitas.
   - Vídeos entram inteiros.
   - Arquivos `.docx` viram telas de texto sobre um fundo da pasta `Fundos/`.
   - Músicas da pasta `musica/` viram a trilha.
   - A receita (opcional) define fundos, divisão de textos, trilha e tela final. Veja [`examples/receita.json`](examples/receita.json).
2. Ajuste no app:
   - arraste os cartões no storyboard;
   - edite textos, tempos e transições no inspetor (a prévia atualiza na hora e mostra o tamanho da letra);
   - use a aba **Projeto** para mudar as regras (tempo por foto, leitura, transições, música, cor e fonte).
3. Clique em **Revisar** para procurar problemas: letra pequena, foto de baixa resolução, vídeo corrompido. Com Shift+clique, a revisão também decodifica os vídeos.
4. Exporte. Há três presets:
   - 🎞️ **Apresentação**: 1080p, para projetor;
   - 📱 **WhatsApp**: 720p, até cerca de 98 MB;
   - ⚡ **Rascunho**: 540p, rápido.

   O tamanho de cada preset vale para o lado menor, então a proporção do projeto é mantida. Um projeto em pé (por exemplo, `output` 1080×1440) sai em 720×960 no WhatsApp e em 540×720 no rascunho.

O app observa o arquivo do projeto. Se o Claude alterar o arquivo pelo MCP, o app recarrega sozinho; se você tiver alterações não salvas, ele mostra um aviso em vez de recarregar. Cada gravação incrementa o campo `revision`, então uma gravação feita em cima de uma versão antiga é recusada em vez de sobrescrever a outra.

Atalhos do app: `Ctrl+S` salva, `Ctrl+Z` / `Ctrl+Y` desfazem e refazem, `←` / `→` trocam de cartão, `Ctrl+D` duplica, `Delete` remove e `Esc` fecha o player.

## Regras padrão

Os valores padrão são pensados para apresentação em projetor. Todos podem ser alterados por projeto, na aba **Projeto** do app ou no campo `rules` do `.mzk`.

- Textos sempre em MAIÚSCULAS. O tempo de tela é `max(6, palavras / 2,8 + 2,5 + 1)` segundos, o que corresponde a uma leitura média.
- Foto: 2 s. Colagem: 3,5 s. Título: 6 s. Palavra (por exemplo, "FIM"): 7 s.
- Vídeos entram inteiros, a 1,25x, com o áudio original. A trilha fica muda durante os vídeos, com fade de 3 s ao entrar e ao sair.
- Há transição entre todos os cartões:
  - 1 s em troca de seção ou quando envolve texto;
  - 0,8 s entre dois vídeos;
  - 0,5 s nos demais casos.
- A música é ajustada ao trecho. Se ela couber com até ±8% de diferença, o andamento é ajustado (sem mudar o tom). Se não couber, ela repete com emenda.

## CLI

```text
mozaik build <pasta> [--out projeto.mzk] [--recipe receita.json] [--force]
mozaik scan <pasta> [--deep]          # inventário + vídeos corrompidos
mozaik estimate <projeto> [--json]     # plano de tempos sem renderizar
mozaik validate <projeto> [--deep]
mozaik stills <projeto>                # só gera as telas
mozaik render <projeto> [--preset projetor-1080p|whatsapp-100mb|rascunho-540p]
mozaik start <projeto> [--preset ...]  # render em segundo plano (job)
mozaik jobs <projeto> | mozaik cancel <projeto> <job>
mozaik qa <video.mp4>                  # A/V, loudness, silêncios
mozaik frame <video> <t> | mozaik sheet <video> | mozaik envelope <video>
mozaik schema -o schema/mozaik.schema.json
mozaik presets | mozaik cache-clean <projeto>
```

## MCP (Claude)

Para registrar o servidor:

```powershell
# depois de instalar (o instalador é por usuário)
claude mcp add -s user mozaik -- "$env:LOCALAPPDATA\Mozaik\mozaik-mcp.exe"
# ou a partir de uma cópia compilada do repositório
claude mcp add -s user mozaik -- <repo>\target\release\mozaik-mcp.exe
```

Enquanto o Claude Code estiver usando o `mozaik-mcp.exe` de `target/release`, o Windows trava o arquivo, e a recompilação do MCP falha com "acesso negado". Para desenvolver, prefira registrar a cópia instalada.

O servidor oferece estas ferramentas:

- **Projeto:** `project_open`, `project_build`, `project_summary`, `project_get`, `project_validate`, `project_patch`.
- **Material e cartões:** `media_scan`, `items_update`, `items_add`, `items_remove`, `items_move`.
- **Tempos e prévias:** `estimate`, `preview_item`, `storyboard` (estes dois devolvem imagens).
- **Render:** `render_start`, `render_status`, `render_cancel`.
- **Conferência do vídeo:** `qa_report`, `video_frame`, `video_sheet`, `audio_envelope`.

Toda edição feita pelo MCP passa pela mesma validação e pelo mesmo controle de revisão do app.

## Esquema do projeto

O tipo `Project` em Rust (`crates/core/src/model.rs`) é a fonte da verdade. Depois de alterá-lo, rode:

```powershell
cd app
npm run gen:schema   # regenera schema/mozaik.schema.json e app/src/schema/mozaik.zod.ts
```

## Antivírus

Alguns antivírus, como o Kaspersky, bloqueiam os scripts de build do Cargo durante a compilação (`os error 5` / `os error 32`). Se acontecer, adicione a pasta `target` do repositório às exclusões.

## Contribuindo

Issues e pull requests são bem-vindos. Antes de abrir um PR, rode `cargo test` e `npm run build` (dentro de `app/`), que faz a checagem de tipos.

## Licença

[MIT](LICENSE) © 2026 LamersV
