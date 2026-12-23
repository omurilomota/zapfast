# Bridge Blood ↔ Rust — contrato (Fase 2, desenho apenas)

> **Status: desenho.** Nenhum código Rust/Blood da bridge foi escrito
> ou compilado nesta sessão (sem `cargo`/`blood` na sandbox). Este
> documento fixa o contrato para a Fase 2; a implementação virá com
> testes de ciclo de vida, erros, cancelamento, concorrência e
> encerramento. A bridge é **interna**: sem API pública, servidor,
> CLI de automação, MCP ou interface para outros programas.

## Princípios (herdados do `src/backend.rs` atual)

- Interface e runtime só se comunicam por comandos (Blood → Rust) e
  eventos (Rust → Blood), com `AccountId` em toda operação e
  tratamento de cancelamento por geração. A UI nunca vê tipos de
  `whatsapp-rust`; o worker Rust traduz para modelos próprios antes
  de enfileirar eventos.
- O runtime Tokio continua em thread própria no lado Rust. A thread
  de UI do Blood nunca é bloqueada: toda chamada FFI é não-bloqueante
  (submeter e retornar; o resultado chega como evento).
- Nenhum panic atravessa a fronteira C ABI: cada `extern "C"` é
  envolvido em `std::panic::catch_unwind`, e qualquer panic vira um
  código de erro + evento de falha, nunca um unwind para o Blood.
- Ownership explícito: a Rust aloca; o Blood apenas consome e libera
  via a função correspondente. Handles opacos (`u64`/`*mut` opaco),
  nunca tipos internos de Rust expostos.

## API (C ABI, proposta)

```c
typedef struct ZapfastBackend ZapfastBackend; // opaco

// Ciclo de vida: um handle por conta (AccountId). Criação inicia o
// runtime Tokio da conta; destroy para o runtime, drena a fila e
// libera o handle. destroy(NULL) é no-op; handle inválido -> erro.
ZapfastBackend* zapfast_backend_create(const char* account_id, char** err);
int             zapfast_backend_destroy(ZapfastBackend* h); // 0 ok, != 0 erro

// Comandos: não-bloqueantes. Serializam para Command (backend.rs) e
// retornam imediatamente. kind = enum estável; payload = JSON UTF-8
// validado no lado Rust; generation permite cancelamento.
int zapfast_backend_send_command(ZapfastBackend* h, uint32_t kind,
                                 const char* payload_json, uint64_t generation);

// Eventos: fila por handle, drenada por poll. O Rust serializa Event
// (backend.rs) para JSON UTF-8 com schema_version. poll retorna o
// próximo evento em buffer alocado pela Rust; o chamador libera com
// zapfast_free. Retorno: 1 evento, 0 vazio, -1 erro (err preenchido).
int  zapfast_backend_poll_event(ZapfastBackend* h, char** out_json,
                                uint64_t* out_len, char** err);
void zapfast_free(void* p); // única função de liberação

// Estado: pergunta não-bloqueante (resultado chega como evento).
int zapfast_backend_shutdown(ZapfastBackend* h); // para o runtime; poll
                                                // drena eventos finais
```

Regras:

1. **Erros explícitos:** códigos inteiros estáveis + `char** err`
   (liberado com `zapfast_free`). Nenhum erro é engolido.
2. **Sem callbacks:** eventos só por `poll_event`. O Blood decide o
   ritmo (por frame / timer de `Cmds.after`).
3. **JSON na fronteira:** mantém os tipos internos encapsulados e
   permite evolução do schema com `schema_version`. Não é uma API
   pública — é a serialização interna da bridge.
4. **Isolamento de contas:** handles independentes; nenhum estado
   compartilhado entre contas; chave SQLCipher de uma conta nunca
   vaza para outra (mesma regra de `paths.rs`/`encryption.rs`).
5. **Encerramento previsível:** `shutdown` → drenar até vazio →
   `destroy`. Sem threads zumbis após `destroy`.
6. **Memória:** toda alocação feita pela Rust é liberada por
   `zapfast_free`; nenhuma alocação do Blood é tocada pela Rust.

## Lado Blood (Fase 2)

`extern service ZapfastBridge` em `Ffi { symbols: ["zapfast_*"] }`
com `allow_ffi: true`, traduzindo para comandos/eventos tipados da
aplicação Blood (nunca protobuf). O adapter vive no pacote Blood,
fora do `src/` de produção, até a Fase 4.

## Testes obrigatórios da Fase 2 (antes de qualquer conta real)

- Ciclo de vida: create/destroy repetidos, destroy duplo (seguro),
  handle nulo.
- Comandos: múltiplas chamadas, geração/cancelamento, payload
  inválido → erro, não crash.
- Eventos: fila vazia, ordem, drenagem após shutdown.
- Concorrência: poll concorrente com envio de comandos; sem
  corrupção de memória (valgrind/ASan quando disponível).
- Panic: forçar panic no worker → erro no chamador, processo vivo.
- Encerramento: shutdown sem hang; nenhuma thread sobrevivente.

## Alternativa considerada

Processo separado (subprocesso Rust + canal IPC) foi descartado para
a Fase 2: maior complexidade de ciclo de vida, serialização e
startup, sem ganho de segurança comprovado sobre a C ABI delimitada
acima. Revisitar apenas se a FFI apresentar limitações medidas.
