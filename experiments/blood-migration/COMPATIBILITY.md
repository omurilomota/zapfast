# Matriz de compatibilidade — ZapFast × Blood 0.0.19

Classificações: **Migrável agora** · **Após PoC** · **Dependente de
integração nativa** · **Permanece em Rust (segurança/dependência)** ·
**Bloqueado (maturidade)**. "Testado" quer dizer executado neste experimento;
o resto vem da leitura dos fontes.

| Componente | Atual | Alternativa em Blood | Estratégia | Evidência |
|---|---|---|---|---|
| Interface desktop | egui 0.38 / eframe (glow) | `pkg/ui` (`ui.run`, `View`, `ui.kit`) | **Testado** em Linux x86-64/X11; paridade não | `blood/zapfast_poc` abre, recebe entrada real e fecha (`validate.sh native-window`). Faltam emoji, RTL, seleção de texto, mídia e outras plataformas. |
| Modelos de aplicação | `src/model.rs` (~5 mil linhas) | Blood puro | **Testado** num subconjunto | `blood/zapfast_poc/src/model.blood`: filtros, busca, ordenação, envio e entregas, 12 testes. |
| Estado da interface | `src/app.rs` (~30 mil linhas) | Blood (`draw`/`on` + `State`) | **Testado** num subconjunto | Estado e eventos em `blood/zapfast_poc/src/app.blood`; extração exige decomposição de `app.rs` (shell + estado + eventos). |
| Backend assíncrono | Tokio thread dedicada (`backend.rs`) | `std.tasks` | **Permanece em Rust**; **testado** atrás da C ABI | `bridge/backend` envolve o `Backend` real sem mudar `src/`, sem conta; runtime assíncrono é do `whatsapp-rust` (`Cargo.toml:96`). `std.tasks` serve à lógica de apresentação, não ao transporte. |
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

## Bloqueios

1. **Blood é pré-alfa**: sem compatibilidade até a 1.0. A versão fica fixada, e
   `ui` como pacote externo não compila no Linux (ver `README.md`).
2. **Distribuição**: `libwgpu_native.so`, Vulkan e x86-64-v3 no Linux; macOS e
   Windows não foram testados.
3. **Keyring**: `pkg/ui/desktop/cred` só tem backend Darwin.
4. **SQLCipher**: `pkg/bsqlite` não cifra.
5. **TLS e criptografia** do Blood não são auditados; proibidos com dados reais.
