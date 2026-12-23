# ZapFast → Blood — experimento de migração

> **Status: Fase 0 (auditoria) concluída; Fase 1 (PoC desktop) escrita, mas
> NÃO compilada nem executada nesta sandbox.** A única entrega validável
> nesta sessão é a auditoria e o plano; o código Blood em
> `blood/zapfast_poc/` só poderá ser aprovado depois de `blood test` /
> `blood build` com a toolchain fixada abaixo. Não declare sucesso a partir
> de uma janela aberta — e aqui nem janela houve.

## Versões fixadas (reprodutibilidade)

| Componente | Versão fixada | Evidência |
|---|---|---|
| ZapFast (este checkout) | `v0.22.1` + commit `010403fc964893f66a0ee3c8b28aa3360d9701ef` (2026-12-20) | `Cargo.toml:3` (`version = "0.22.1"`); `gh api` confirmou que o commit-base é posterior ao tag `v0.22.1` (2026-12-13). O experimento parte deste commit, não do tag. |
| Blood | `v0.0.19` (2026-12-22) | `gh api repos/anomalyco/blood/releases/latest`; `releases/0.0.19.md` no clone de auditoria (`/tmp/blood-audit`, commit `06502eb`). Arquivo: `blood-0.0.19-linux-x86_64.tar.gz`, SHA-256 `1ed9c1a22f26a5de04901a0cd2ac4e5dc86fc74dc1151231d30cc01f88a1b9c8`. |
| whatsapp-rust | rev `8d17998a49e08ffbc3d7ff24ba0df88819928572` | `Cargo.toml:96` (features: `sqlite-storage`, `tokio-*`, `voip`, `ring`). |
| Rust toolchain do ZapFast | `1.98.0` (rustfmt + clippy) | `rust-toolchain.toml`. |

A fonte de verdade da auditoria do Blood foi o **código-fonte clonado**
(`git clone --depth 1 https://github.com/anomalyco/blood`), não a
documentação isolada: assinaturas foram conferidas em `pkg/ui/*`,
`pkg/ui/app/runner.blood`, `pkg/ui/desktop/*`, `pkg/bsqlite/README.md`
e nos exemplos oficiais (`pkg/ui/examples/checklist.blood`).

## Por que o PoC não foi compilado aqui (bloqueio comprovado)

1. **Sem toolchain:** `blood`, `cargo` e `rustc` não existem na sandbox
   (`which` vazio); só há `gcc` — sem `clang` (Blood Linux exige
   Clang 16+ e, para janela nativa, wgpu-native v29 + Vulkan/Wayland).
2. **Download bloqueado pelo allowlist da sandbox:** o release do Blood
   redireciona para `release-assets.githubusercontent.com` /
   `objects.githubusercontent.com`, fora dos hosts permitidos
   (`github.com`, `codeload.github.com`, `api.github.com`, npm, PyPI).
   `gh release download` e `curl -L` falharam com EOF/SSL (registrado em
   `BASELINE.md`). Não foi tentado nenhum espelho não verificado.
3. **Sem root** para `apt-get install clang`.

Logo: **nenhum benchmark, nenhum `blood test` e nenhuma captura de tela
podem ser reivindicados neste incremento.** O PoC foi escrito
espelhando, função a função, o exemplo oficial `ui.checklist` (mesma
assinatura de `ui.run`, `draw`/`on`, `v.col`/`v.row`/`v.text`/
`v.button`/`v.field`, `ui.Theme.dark()/light()`, `ui.FieldSpec {}`),
que é a única garantia disponível sem compilador.

## Arquitetura decidida (após auditoria)

```text
                 ZAPFAST (Blood)
                    |
       UI (pkg/ui)  App State (Blood)   App Logic (Blood)
                    |
              Native Adapter (Blood, extern service)
                    |
                  C ABI  (bridge/ — contrato em bridge/CONTRACT.md)
                    |
             RUST INFRASTRUCTURE (sem alteração no produto)
                    |
       whatsapp-rust   SQLCipher (rusqlite)   mídia nativa / VOIP
```

Princípios que a auditoria confirmou e que não podem ser afrouxados:

- O protocolo **permanece** em `whatsapp-rust` (`AGENTS.md`: "Do not
  reimplement pieces of it"). `pkg/proto` é apenas um codec genérico;
  não é um substituto aprovado.
- O arquivo permanece **SQLite + SQLCipher** com chave no keyring do SO
  (`src/archive/encryption.rs`). `pkg/bsqlite` é um SQLite puro em Blood
  **sem SQLCipher** — substituí-lo seria regressão de segurança.
- Criptografia/TLS de Blood são pré-alfa e **não auditados**
  (`releases/0.0.19.md`, `skills/blood/SKILL.md`): proibidos para dados
  reais. O keyring de `pkg/ui/desktop` (`cred.blood`) só valida chaves/
  segredos e só tem backend Darwin implementado — não substitui o
  `keyring-core` multiplataforma.
- A fronteira Blood↔Rust é **interna**: handles opacos, fila de eventos
  (sem callbacks), `catch_unwind` no lado Rust, sem panics cruzando a
  fronteira. Nenhuma API pública, servidor, MCP ou automação — regras
  de `AGENTS.md` e da §9 do briefing.

Ver `AUDIT.md` (o que foi inspecionado) e `COMPATIBILITY.md` (matriz
com classificação e evidência por componente).

## O que foi implementado (Fase 1 — PoC, sintético)

`blood/zapfast_poc/` — aplicação desktop **inteiramente em Blood**,
com dados sintéticos (nenhuma conta, nenhum backend):

- Janela nativa via `ui.run` (dark/light), navegação lateral
  (Chats/Calls/Updates/Communities/Settings), lista de conversas
  rolável (`v.scroll`), área de mensagens, composer (`v.field`),
  botões, troca de tema, estado imutável por frame (`draw`/`on`).
- Modelos puros em `src/model.blood`, mapeados de `src/model.rs`
  (`Chat`, `Message`, `Delivery`, `ChatFilter`): filtro, contagem de
  não lidas, envio de texto sintético, ordenação por atividade.
- Testes: `model_tests.blood` (lógica pura) e `main_tests.blood`
  (headless: `ui.Scene.open` + `ui.Window.headless(.Dark)` +
  `step_with`/`dispatch_with`, no padrão de `pkg/ui/run_tests.blood`).

## Critérios de aprovação por fase (objetivos)

| Fase | Critério (falha = não avançar) |
|---|---|
| 0 | Versões fixadas + matriz com evidência + baseline de ambiente registrado. **Feita** (exceto benchmarks: sem toolchain — ver `BASELINE.md`). |
| 1 | `blood test` e `blood build` verdes no 0.0.19; janela abre, navega, compõe e troca de tema; testes headless passam. **Pendente de compilação.** |
| 2 | Bridge C-ABI: create/destroy, comando, evento, erro, cancelamento, encerramento limpo; testes de concorrência/memória sem vazamento. |
| 3 | Lógica de aplicação (modelos, filtros, paginação, eventos) em Blood com testes de equivalência vs. Rust. |
| 4 | Sessão manual real (parear, ler, enviar) sem perda de dados. Testes reais com WhatsApp **sempre manuais e autorizados**. |
| 5 | Abrir `archive.db` existente sem perda, segredo exposto ou mudança incompatível. |
| 6/7 | Paridade progressiva; distribuição Linux x86-64 primeiro. |

## Proporção migrada (contabilidade honesta)

Hoje: **0%** do produto. O PoC é código novo sintético, fora de
`src/`; não conta como migração. Contabilizará-se apenas o que for
substituído de fato no produto, medido por linhas/funcionalidades em
`src/` removidas — nunca por "interface em Blood sobre Rust intacto".

## Próximo incremento técnico

Com a toolchain instalada (Clang 19+ + wgpu-native v29 + dev packages
Wayland/XCB/xkbcommon/FreeType/HarfBuzz/Fontconfig):

1. `cd experiments/blood-migration/blood && blood load . && blood test zapfast_poc`
2. Corrigir diagnósticos até `blood check`/`blood lint` limpos.
3. `blood build zapfast_poc.main -o /tmp/zapfast-poc` e executar
   manualmente (janela nativa, dados sintéticos).
4. Só então: Fase 2 (bridge mínima, sem conta real).
