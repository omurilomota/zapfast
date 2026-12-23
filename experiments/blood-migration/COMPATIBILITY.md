# Matriz de compatibilidade — ZapFast × Blood 0.0.19

Classificações: **Migrável agora** · **Após PoC** · **Dependente de
integração nativa** · **Permanece em Rust (segurança/dependência)** ·
**Bloqueado (maturidade)**. Toda afirmação tem evidência no fonte.

| Componente | Atual | Alternativa em Blood | Estratégia | Evidência |
|---|---|---|---|---|
| Interface desktop | egui 0.38 / eframe (glow) | `pkg/ui` (`ui.run`, `View`, `ui.kit`) | **Após PoC** — Fase 1 é o PoC | `pkg/ui/app/runner.blood:2764`; `pkg/ui/examples/checklist.blood`; `Cargo.toml:46-48`. Sem renderer Linux (wgpu-native v29), `ui.run` retorna 2 (`pkg/ui/README.md`). |
| Modelos de aplicação | `src/model.rs` (~5 mil linhas) | Blood puro | **Após PoC** — Fase 3 | Tipos puros sem protocolo (`model.rs:295` `Chat`, `:625` `Message`); PoC já mapeia um subconjunto em `blood/zapfast_poc/src/model.blood`. |
| Estado da interface | `src/app.rs` (~30 mil linhas) | Blood (`draw`/`on` + `State`) | **Após PoC** | Padrão `ui.run` confirmado; extração exige decomposição de `app.rs` (shell + estado + eventos). |
| Backend assíncrono | Tokio thread dedicada (`backend.rs`) | `std.tasks` | **Permanece em Rust** (esta camada) | `backend.rs:1-6`; runtime assíncrono é do `whatsapp-rust` (`Cargo.toml:96`). `std.tasks` serve à lógica de apresentação, não ao transporte. |
| Protocolo WhatsApp | `whatsapp-rust` (git rev pinada) | — (sem equivalente aprovado) | **Permanece em Rust** | Regra explícita em `AGENTS.md`; `pkg/proto` é codec genérico, sem schema do WhatsApp (`pkg/proto/reader.blood`). |
| Arquivo de histórico | SQLite + SQLCipher + keyring | `pkg/bsqlite` (sem SQLCipher) | **Permanece em Rust** | `src/archive/encryption.rs:1,253`; `pkg/bsqlite/README.md` (SQLite puro, sem cipher). Substituir = perder criptografia. |
| Chaves do sistema | `keyring-core` (multiplataforma) | `pkg/ui/desktop` `cred.blood` | **Permanece em Rust** | `cred.blood:44-50` só valida; backend só Darwin (`cred_darwin.blood`). |
| Áudio e vídeo (mídia) | `audio.rs`, `call_audio.rs`, `video.rs`, `image`, `rasterlottie` | `pkg/audio` (parcial, não verificado por assinatura) | **Após PoC / avaliar** | Sem substituto seguro confirmado; playback de voz e stickers continuam em Rust na Fase 4-6. |
| Chamadas | `whatsapp-rust` `voip` | — | **Permanece em Rust** | `Cargo.toml:96` (`voip`); `src/calls.rs` é máquina de fases sobre stanzas; codecs/relay são da biblioteca. |
| Protobuf | `whatsapp-rust` / `waproto` | `pkg/proto` | **Avaliar** (só para dados próprios da app, nunca protocolo) | `pkg/proto` genérico; raw protobuf do archive é lido pelo worker Rust. |
| Sistema operacional (arquivos, notif., clipboard, URL) | fastframe + crates nativos | `pkg/ui/desktop.Host` | **Após PoC** | `pkg/ui/desktop/desktop.blood:115-170` (open/save/notify/clipboard/open_url) — superfície parcial; tray/autostart/single-instance sem equivalente confirmado. |
| Notificações / bandeja / autostart | `notify.rs`, `autostart.rs`, `single_instance.rs` | `ui.desktop.notify` / — | **Dependente de integração nativa** | `notify` existe (`desktop.blood:140`); tray/autostart/single-instance sem equivalente em Blood. |
| i18n, tema, atalhos, acessibilidade | `i18n.rs`, `theme.rs`, `ui/keys.rs`, `a11y.rs` | `pkg/ui` (a11y, `v.key`) | **Após PoC** | `pkg/ui` tem a11y e `View.key` (`view.blood:2690`); catálogo `assets/i18n/` é gerado pelo mantenedor — não tocar. |
| Persistência de preferências | `settings.rs` (JSON local) | Blood puro + `std.sys.Fs` | **Migrável agora** (após PoC de estado) | Sem dependência de protocolo; formato deve ser compatível com o Rust. |
| Link preview / HTTP | `reqwest` + proxy | `pkg/http` | **Permanece em Rust** (TLS não auditado) | `pkg/tls` e `pkg/http/tls` não auditados (`releases/0.0.19.md`). |
| Stickers / Lottie / GIF | `rasterlottie`, `zip`, `image` | — | **Permanece em Rust** | Sem rasterizador Lottie nem decodificador GIF equivalente confirmado. |
| Criptografia própria | `aes`/`cbc`/`hkdf`/`ring` (sticker packs) | — | **Permanece em Rust** | `std.crypto` não auditado; AGENTS.md proíbe enfraquecer criptografia. |

## Bloqueios com evidência técnica

1. **Toolchain fora da sandbox** — `blood`/`cargo`/`clang` ausentes;
   download do release bloqueado pelo allowlist (ver `BASELINE.md`).
   Bloqueia Fases 0-2 até ambiente montado.
2. **Renderer Linux** — `ui` exige Clang 19+, wgpu-native v29,
   Vulkan, Wayland/XCB/xkbcommon/FreeType/HarfBuzz/Fontconfig
   (`pkg/ui/README.md`); sem isso, só headless.
3. **Keyring multiplataforma** — `pkg/ui/desktop/cred` só valida e só
   tem backend Darwin; Linux/Windows dependem de FFI nativa própria.
4. **SQLCipher** — `pkg/bsqlite` não cifra; o archive exige
   `rusqlite` + SQLCipher vendored (`Cargo.toml:108`).
5. **TLS/crypto auditados** — proibidos os de Blood para dados reais;
   `reqwest`/`ring` permanecem.
6. **Pré-alfa** — APIs sem garantia de estabilidade até 1.0
   (`releases/0.0.19.md`); pin de versão obrigatório.
