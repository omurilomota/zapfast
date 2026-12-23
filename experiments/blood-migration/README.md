# ZapFast × Blood

Experimento isolado: uma interface em [Blood](https://github.com/anomalyco/blood)
0.0.19 sobre um worker em Rust, ligados por uma C ABI. Nada em `src/` foi
alterado e o produto não depende de nada daqui. **0% do ZapFast foi migrado.**

## O que funciona

| Peça | Estado |
|---|---|
| `blood/zapfast_poc` | Janela em Blood: navegação, lista, busca, filtros, histórico, envio, tema, estados vazios e de erro, layout estreito. Só dados inventados. |
| `bridge/rust` + `zapfast_bridge.h` | C ABI com handles inteiros, filas limitadas, contenção de panics e um worker Tokio sintético. |
| `blood/zapfast_bridge` | A mesma janela sobre o worker Rust, via FFI do Blood. |
| `bridge/backend` | O `Backend` **real** do ZapFast atrás da mesma ABI. |
| `blood/zapfast_real` | A mesma janela sobre o `Backend` real, com uma conta inventada e sem rede. |
| `blood/zapfast_bench` + `scripts/bench.sh` | Medições; resultados em [BASELINE.md](BASELINE.md). |

```text
 Blood    zapfast_poc (estado, modelo, desenho)
              │ outbox de comandos ↓        ↑ apply(evento)
          zapfast_bridge (sync a cada volta, nunca espera)
 ─────────────┼──── C ABI: bytes JSON + handles u64 ────────────
 Rust     bridge/rust (filas limitadas, catch_unwind, Tokio)
              ├── mock.rs: conversas inventadas        ← zapfast_bridge.main
              └── bridge/backend → zapfast::Backend    ← zapfast_real.main
                       whatsapp-rust · SQLCipher · keyring · mídia · VOIP
```

Pela fronteira passam só `Chat`, `Message` e comandos de texto do
[contrato](bridge/CONTRACT.md). Com o backend real, o id de uma conversa direta
contém o número de telefone, então comandos e eventos não podem ir para logs.
Ponteiros, protobuf, chaves, o endereço de quem não tem nome, textos de erro do
backend e conversas trancadas não passam.

## Rodar

Linux x86-64 com a toolchain do [workflow](../../.github/workflows/blood-migration.yml),
que instala tudo com SHA-256 fixado (Ubuntu 24.04):

```sh
experiments/blood-migration/scripts/validate.sh          # tudo
experiments/blood-migration/scripts/validate.sh --list   # etapas
experiments/blood-migration/target/validate/zapfast-bridge   # a janela
```

O script sai com 0 só se tudo passou, 1 se algo falhou e 2 se algo não pôde
rodar; nada é pulado em silêncio. `native-window` abre a janela real num
display virtual, clica, digita, envia e sai pelo botão Quit. `backend-window`
faz o mesmo sobre o backend real: cria uma conta inventada com arquivo cifrado,
num keyring e numa sessão D-Bus próprios, dentro de um namespace **sem rede**, e
recusa-se a abri-la se houver uma. As capturas ficam em `target/validate/native/`
e `target/validate/real/`, e nos artefatos do workflow.

`zapfast-real <pasta>` conecta ao WhatsApp quando há rede. Não o rode numa
conta de verdade.

## Avaliação

1. **Blood faz esta interface?** Sim, em escala de PoC, com janela e testes
   headless. Seleção de texto entre mensagens, emoji, RTL, menus, mídia,
   bandeja e leitor de tela não foram testados.
2. **Blood chama Rust com segurança?** Sim. 7 testes Blood↔Rust e um programa
   C sob ASan/UBSan. A biblioteca Rust em si não foi instrumentada.
3. **Quanto custa a fronteira?** A chamada, cerca de 1 ns. O custo é o JSON:
   0,7 ms para ir e voltar com 1000 conversas.
4. **O backend real cabe atrás dela?** Sim, sem mudar `src/`. A janela lê o
   arquivo SQLCipher pelo keyring, abre conversas, marca como lida, tem o envio
   recusado por estar offline e encerra o runtime. Um envio **aceito** só foi
   exercitado contra um substituto roteirizado (`rehearsal.rs`), porque o real
   exige conta conectada.
5. **O que falta no backend para isso?** Nada indispensável. Seus eventos não
   dizem a que comando respondem, mas ele atende em ordem e devolve o número de
   `ListChatShared`; o adaptador põe cada operação entre dois desses e sabe a
   resposta pela posição ([contrato](bridge/CONTRACT.md#correlação)). O preço é
   uma operação por vez e duas consultas vazias ao arquivo.
6. **O que tem de ficar em Rust?** Protocolo, SQLCipher, keyring, TLS, mídia e
   chamadas; ver [COMPATIBILITY.md](COMPATIBILITY.md).
7. **É mais rápido?** Depende: decodificar foi mais rápido, ordenar mais lento,
   buscar 5 a 20% mais rápido. A memória em repouso não melhorou.
8. **O binário fica menor?** Não numa migração real: o backend continua
   inteiro, e soma-se o runtime de UI.
9. **Dá para distribuir?** Ainda não. Só Linux x86-64 foi testado, e exige
   `libwgpu_native.so`, Vulkan e CPU x86-64-v3. O ZapFast atende Linux, macOS e
   Windows.
10. **Vale migrar agora?** Não. É tecnicamente viável, mas o Blood é
    pré-alfa, sem compatibilidade entre versões, e o ganho medido não paga
    reescrever a interface. Vale manter o experimento e reavaliar.

## Limites do Blood 0.0.19 encontrados

- `ui` como dependência externa não compila a janela Linux: o compilador proíbe
  assembly inline em pacotes externos e o próprio `ui` usa
  ([anomalyco/blood#229](https://github.com/anomalyco/blood/issues/229)).
  `validate.sh` contorna montando um workspace temporário com os pacotes
  verificados por `blood pkg fetch`, como nos exemplos oficiais. Com isso o C
  do `ui` passa a ter a confiança de código local.
- O renderer usa `#embed`, logo exige Clang 19, não os 16 do guia geral.
- `lib_dirs` só aceita caminhos dentro do pacote; a biblioteca Rust é copiada
  para `zapfast_bridge/native/`.
- Toda mensagem do laço redesenha a janela. Consultar o worker por timer custou
  13,6% de CPU em repouso; pela espera do próprio laço, cerca de 0,1%.
- `Shell.fd`, que acordaria o laço quando chega um evento, só existe no macOS. No
  Linux o laço passa a acordar a cada 4 ms, pior que os 250 ms usados aqui.
- `find_fold_from` ignora caixa só em ASCII; a busca usa `lower` para achar "É".

## Próximo passo

A [comparação com Rust e Odin](../odin-migration/README.md) recomenda encerrar a
migração. Só se ela for retomada:

Exercitar um envio aceito pelo `Backend` real, contra um servidor de teste local
ou, com autorização explícita, uma conta descartável. É o único trecho do fluxo
que ainda depende do substituto. Falta também um evento para o estado da ligação:
com o keyring trancado, a janela fica em "Connecting" sem dizer por quê.
