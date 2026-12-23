# Auditoria — ZapFast (0.22.1 / `010403f`) e Blood (0.0.19)

Método: leitura dos fontes no checkout e no clone de auditoria do Blood
(`git clone --depth 1 https://github.com/anomalyco/blood`, HEAD `06502eb`),
mais `gh api` para versões. Nenhum dado de usuário foi lido; nenhum teste
do ZapFast foi executado (sem `cargo` na sandbox — ver `BASELINE.md`).

## 1. ZapFast

### 1.1 Escala e forma

~129 mil linhas em `src/` (só `.rs`): `src/backend/worker.rs` ≈ 30,8 mil,
`src/app.rs` ≈ 30,3 mil, `src/demo.rs` ≈ 30,8 mil, `src/ui/conversation.rs`
≈ 15,5 mil, `src/archive.rs` ≈ 8,3 mil, `src/calls.rs` ≈ 5,8 mil,
`src/model.rs` ≈ 5,0 mil, `src/backend.rs` ≈ 2,2 mil. **2.719** ocorrências
de `#[test]` em `src/` + `tests/`. Benchmarks ignorados existentes:
`src/backend/worker/catch_up_bench.rs`, `write_batching.rs`
(`history_write_bench`), `src/demo/perf.rs` (harness de frames egui).

### 1.2 Arquitetura atual (confirmada nos fontes)

- **Entrada:** `src/main.rs` (clap, `Cli`) → `src/app.rs` (shell de
  processo: tema, janela, tray, updates; loop de frames).
- **UI → App:** `src/ui/*` desenha e empilha `model::Action`
  (`src/model.rs:2968`); `app.rs` aplica após o frame. Views **nunca**
  tocam protobuf (`AGENTS.md`).
- **App → Backend:** `src/backend.rs` é o canal para um runtime Tokio
  em thread própria. `Command` (`backend.rs:168`) e `Event`
  (`backend.rs:1344`) são os únicos tipos que cruzam; eventos acordam a
  janela via `Waker`. Cada conta tem um `Backend` próprio
  (`src/account.rs`); `ChatId` é único só dentro da conta.
- **Backend:** `src/backend/worker.rs` (Tokio, `whatsapp-rust` `Bot`/
  `Client`, archive, downloads, fotos de perfil). Tradução protobuf →
  modelos próprios em `classify()`/`parse_conversation()` e
  `worker/interactive.rs`. Submódulos: `archive_chats`, `calls`,
  `favorite_chats`, `interactive`, `polls`, `stickers`, `statuses`, …
- **Persistência:** `src/archive.rs` (SQLite: chats, mensagens,
  contatos, privacy-ids; guarda o **protobuf bruto** de cada mensagem
  porque as chaves de anexo vivem nele). `src/archive/encryption.rs`:
  SQLCipher (`rusqlite` feature `bundled-sqlcipher-vendored-openssl`,
  `Cargo.toml:108`) + chave aleatória de 32 bytes no keyring do SO
  (`keyring-core`, `Zeroizing`); migração plaintext verifica staging
  criptografado antes de substituir atomicamente. Batches/transações
  aninhadas (`Archive::begin_batch`).
- **Camadas que não dependem do protocolo** (candidatas a Blood):
  `model.rs` (tipos puros), `settings.rs` (1801 linhas), `theme.rs`,
  `paths.rs` (757), `i18n.rs`, `nav.rs`, `util.rs`, `markup.rs`,
  `bidi.rs`, `emoji.rs`, filtros/paginação em `app.rs` (`PAGE = 60`).
- **Dependências críticas:** `whatsapp-rust` git rev pinada
  (`Cargo.toml:96`, features `voip` etc.), `eframe`/`egui` 0.38
  (glow), `rusqlite`+SQLCipher, `keyring-core`, `tokio` 1.
- **Regras vinculantes (`AGENTS.md`):** sem bots/automação/API pública/
  MCP/telemetria; protocolo só via `whatsapp-rust`; não copiar fonte de
  dependências; não tocar em `assets/i18n/`; paridade multiplataforma;
  nunca ler conteúdo de `archive.db` em diagnóstico; nunca logar
  mensagens, telefones, QR ou chaves.

### 1.3 Pontos de atrito para a migração

- `app.rs` (30 mil linhas) mistura shell de processo, estado, eventos
  e lógica de apresentação — a extração da lógica de aplicação para
  Blood (Fase 3) exige decomposição prévia, não tradução mecânica.
- Chamadas (`calls.rs`, `call_audio.rs`, `video.rs`, `video_rate.rs`):
  máquina de fases alimentada por stanzas do protocolo; codecs e
  transporte são do `voip` — permanece em Rust.
- Mídia: `image`, `rasterlottie`, `zip` (stickers `.wastickers`),
  `audio.rs`/`call_audio` (microfone, saída, eco) — sem substituto
  seguro em Blood; `pkg/audio` é parcial (ver §2).

## 2. Blood (0.0.19)

### 2.1 O que foi verificado no código

- **Compilador/CLI:** self-hosted; `blood load` / `blood test` /
  `blood check` / `blood lint` / `blood build` / `blood map` /
  `blood show`. Incremental com store local (`.blood/store`).
  Pré-alfa, **sem back-compat antes de 1.0** (`AGENTS.md`,
  `releases/0.0.19.md`). Build Linux x86-64 exige **glibc 2.27+,
  Clang 16+**, CPU x86-64-v3; janela nativa exige wgpu-native v29,
  Vulkan, Wayland/XCB, xkbcommon, FreeType, HarfBuzz, Fontconfig.
- **`pkg/ui`:** toolkit nativo GPU (`pkg/ui/package.blood`: fontes C
  Linux `shell_linux.c`/`wgpu_linux.c`/`text_linux.c`/`a11y_linux.c`).
  Entrada: `ui.run(title, w, h, state, draw, on)` — `draw: (S, mut
  View<Msg>) -> ()`, `on: (mut S, move Msg, mut Cmds<Msg>) -> ()`
  (`pkg/ui/app/runner.blood:2764`, alias `ui.run` usado em
  `pkg/ui/examples/checklist.blood`). `ui.App`/`ui.dispatch_with`
  para testes headless (`pkg/ui/step.blood:3354`). Componentes
  confirmados por assinatura: `v.col`/`v.row`/`v.scroll`/`v.grid`
  (`view.blood:673-707`), `v.text`/`v.label`/`v.button`/`v.rect`/
  `v.space` (1359-2456), `v.field`/`v.text_field` + `FieldSpec`
  (2206-2340), `ui.Theme.dark()/light()` (2845-2859), `ui.kit`
  (switch, button, divider), `ui.desktop.Host` (`.Live`/`.Memory`).
  Testes headless oficiais usam `ui.Window.headless(.Dark)` +
  `w.step_with(app, mut sh, ui.OutlineText {}, draw)`.
  **Sem headless, `ui.run` retorna 2** (janela não abriu).
- **`pkg/ui/desktop`:** `open_files`, `save_file`, `notify`,
  `poll_notification_click`, clipboard de arquivos/PNG, `open_url`,
  `reveal_file`, `set_dock_badge` (`desktop.blood:115-170`), tudo
  atrás de `needs { Host }`. `cred.blood` **só valida** chaves e
  segredos (`validate_credential_key/secret`); o único backend de
  segredos é Darwin (`cred_darwin.blood`/`keychain_darwin.m`) — não há
  keyring Linux/Windows aqui.
- **`pkg/bsqlite`:** SQLite 3 puro em Blood (leitor + escritor, WAL,
  FTS5 externo). README explícito: **sem criptografia** — nenhuma
  menção a SQLCipher/cipher no pacote. Conjunto SQL parcial
  (sem `WITH RECURSIVE`, joins `RIGHT`/`FULL`/`NATURAL`, `GLOB`/
  `REGEXP`/`MATCH`, custom collations). Não equivale ao archive.
- **`pkg/proto`:** codec protobuf genérico (Reader/Writer/Field).
  Não conhece o schema do WhatsApp — não substitui `whatsapp-rust`.
- **`std.tasks` / concorrência:** `race`, `provide` de serviços,
  efeitos (`needs`/`fails`) — viável para a lógica de apresentação,
  mas o runtime assíncrono do backend (Tokio + `whatsapp-rust`)
  permanece em Rust.
- **FFI:** `extern service` + `Ffi { symbols: [...] }` no manifesto;
  `allow_ffi`/`allow_callbacks` para deps com código nativo
  (`docs/guide/ffi.md`); `extern service` mapeia `[T]` para
  `(ptr, size_t)`, `std.ffi.CStr` para `const char *`; `@export`/`@c_fn`
  para exportar. Isso sustenta o contrato C-ABI da Fase 2.
- **Segurança:** `std.crypto`, BLAKE3 em `std.hash`, `pkg/bls`,
  `pkg/jwt`, `pkg/kzg`, `pkg/merkle`, `pkg/secp256k1`, `pkg/tls`,
  `pkg/http/tls` são **não auditados** (`releases/0.0.19.md`).
  Proibidos para proteger dados reais.

### 2.2 Hipóteses que a auditoria NÃO confirmou

- Que `pkg/ui` reproduza a identidade visual egui/fastframe (rail de
  52pt, glass, animações de página) — a toolkit é Expressiva, mas o
  design system do ZapFast precisa ser recriado e medido.
- Que o desempenho de renderização/lista longa seja igual ou melhor
  — nenhum benchmark foi executado.
- Que `pkg/audio` cubra captura, playback, eco e codecs de chamada —
  não foi verificado por assinatura nesta sessão; classificado como
  "avaliar" na matriz.

## 3. Maiores riscos (ordenados)

1. **Toolchain indisponível na sandbox** — impede validar qualquer
   PoC até que o ambiente de Fase 0 seja montado fora dela.
2. **Pré-alfa sem back-compat** — o 0.0.19 pode mudar APIs antes de
   1.0; fixar a versão e o SHA do release é obrigatório.
3. **UI Linux sem renderer** — sem wgpu-native/dev packages, só testes
   headless rodam; `ui.run` retorna 2.
4. **Chamadas e mídia** — dependem de `voip`/codecs nativos; qualquer
   tentativa de "migrar" aqui violaria a regra do protocolo.
5. **Persistência** — `bsqlite` sem SQLCipher é regressão de segurança
   se usado para o archive; keyring de Blood incompleto.
6. **Monólito `app.rs`/`worker.rs`** — extração para Blood sem testes
   de equivalência seria regressão silenciosa; o PoC não toca neles.
