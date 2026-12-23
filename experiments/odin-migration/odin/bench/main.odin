// The Odin third of the comparison in SPEC.md. The others are `rust/`
// and `blood/zapfast_compare/`; each prints the lines `scripts/compare.py` reads.
package bench

import "core:encoding/json"
import "core:fmt"
import "core:os"
import "core:slice"
import "core:strconv"
import "core:strings"
import "core:time"
import mu "vendor:microui"

import app "../zapfast"
import "../bridge"

WARM_UPS :: 3
ROUNDS :: 15

FIRST := [8]string{"Ana", "Bruno", "Célia", "Davi", "Érica", "Flávio", "Graça", "Hugo"}
LAST := [8]string{"Almeida", "Barros", "Conceição", "Duarte", "Esteves", "Farias", "Gonçalves", "Íris"}
TEXTS := [8]string {
	"Bom dia! Tudo certo para hoje?",
	"Vou passar no mercado e comprar CAFÉ.",
	"Reunião às 10h, sala 3",
	"Obrigado pela ajuda ontem",
	"Te ligo depois do almoço",
	"O café está pronto",
	"Fotos da viagem à praia",
	"Relatório enviado, confira por favor",
}
EPOCH :: 1_700_000_000

chat :: proc(i, n: int) -> app.Chat {
	return {
		id = fmt.aprintf("chat-%d", i),
		name = fmt.aprintf("%s %s %d", FIRST[i % 8], LAST[i / 8 % 8], i),
		kind = i % 4 == 0 ? .group : .direct,
		last_activity = i64(EPOCH + i * 7919 % n / 2),
		unread = u32(i % 3),
		favorite = i % 7 == 0,
		preview = fmt.aprintf("%s #%d", TEXTS[i % 8], i),
	}
}

message :: proc(prefix: string, i, chats: int, delivery: app.Delivery, suffix := "") -> app.Message {
	return {
		id = fmt.aprintf("%s-%d", prefix, i),
		chat = fmt.aprintf("chat-%d", i % chats),
		from_me = i % 2 == 1,
		sender = strings.clone(i % 2 == 1 ? "You" : FIRST[i % 8]),
		text = fmt.aprintf("%s Mensagem %d%s", TEXTS[i / 2 % 8], i, suffix),
		timestamp = i64(EPOCH + i),
		delivery = delivery,
	}
}

chats :: proc(n: int) -> (rows: [dynamic]app.Chat) {
	reserve(&rows, n)
	for i in 0 ..< n {append(&rows, chat(i, n))}
	return
}

messages :: proc(prefix: string, from, to, chats: int, delivery: app.Delivery, suffix := "") -> (rows: [dynamic]app.Message) {
	reserve(&rows, to - from)
	for i in from ..< to {append(&rows, message(prefix, i, chats, delivery, suffix))}
	return
}

// FNV-1a.
Sum :: distinct u64
SUM :: Sum(14695981039346656037)

add_text :: proc(sum: ^Sum, text: string) {
	for b in transmute([]byte)text {sum^ = (sum^ ~ Sum(b)) * 1099511628211}
}

add_number :: proc(sum: ^Sum, n: i64) {
	buf: [32]byte
	add_text(sum, strconv.write_int(buf[:], n, 10))
	add_text(sum, ",")
}

add_chats :: proc(sum: ^Sum, rows: []app.Chat) {
	for c in rows {
		add_text(sum, c.id)
		add_text(sum, c.name)
		add_text(sum, c.preview)
		add_number(sum, i64(c.kind))
		add_number(sum, c.last_activity)
		add_number(sum, i64(c.unread))
		add_number(sum, i64(c.favorite))
	}
}

add_messages :: proc(sum: ^Sum, rows: []app.Message) {
	for m in rows {
		add_text(sum, m.id)
		add_text(sum, m.chat)
		add_text(sum, m.sender)
		add_text(sum, m.text)
		add_number(sum, i64(m.from_me))
		add_number(sum, m.timestamp)
		add_number(sum, i64(m.delivery))
	}
}

sum_store :: proc(s: ^app.Store) -> Sum {
	sum := SUM
	add_chats(&sum, s.chats[:])
	add_messages(&sum, s.messages[:])
	return sum
}

sum_rows :: proc(rows: []int) -> Sum {
	sum := SUM
	for ix in rows {add_number(&sum, i64(ix))}
	return sum
}

since :: proc(from: time.Tick) -> int {return int(time.tick_since(from))}

// One measured case: `inner` runs per round, each timed by `op` itself, which
// returns its nanoseconds and the sum of its result.
Op :: #type proc(input: rawptr) -> (took: int, sum: Sum)

run :: proc(name: string, inner: int, input: rawptr, op: Op) {
	rounds: [ROUNDS]int
	sum: Sum
	fmt.printf("case\t%s\t%d\t", name, inner)
	for round in -WARM_UPS ..< ROUNDS {
		total := 0
		for _ in 0 ..< inner {
			took: int
			took, sum = op(input)
			total += took
			free_all(context.temp_allocator)
		}
		if round >= 0 {rounds[round] = total}
	}
	fmt.printf("%d\t", u64(sum))
	for total, ix in rounds {fmt.printf(ix == 0 ? "%d" : ",%d", total)}
	fmt.println()
}

// Percentiles of single operations.
latency :: proc(name: string, took: []int) {
	slice.sort(took)
	n := len(took)
	at :: proc(took: []int, p: int) -> int {return took[(len(took) * p + 99) / 100 - 1]}
	fmt.printfln("latency\t%s\t%d\t%d\t%d\t%d\t%d", name, n, at(took, 50), at(took, 95), at(took, 99), took[n - 1])
}

value :: proc(name: string, n: int) {fmt.printfln("value\t%s\t%d", name, n)}

ensure_ok :: proc(status: bridge.Status, loc := #caller_location) {
	if status != .Ok {panic(fmt.tprint("the bridge refused:", status), loc)}
}

logic :: proc() {
	for size in ([][2]int{{5, 2000}, {1000, 50}, {10_000, 5}, {100_000, 1}}) {
		s := app.Store {
			chats = chats(size[0]),
		}
		defer app.destroy_store(&s)
		run(fmt.tprintf("filter_sort_%d", size[0]), size[1], &s, proc(input: rawptr) -> (took: int, sum: Sum) {
			from := time.tick_now()
			rows := app.visible_chats((^app.Store)(input), .Unread, "")
			took = since(from)
			sum = sum_rows(rows)
			delete(rows)
			return
		})
		if size[0] < 1000 {continue}
		run(fmt.tprintf("search_%d", size[0]), max(1, size[1] / 5), &s, proc(input: rawptr) -> (took: int, sum: Sum) {
			from := time.tick_now()
			rows := app.visible_chats((^app.Store)(input), .All, "CAFÉ")
			took = since(from)
			sum = sum_rows(rows)
			delete(rows)
			return
		})
	}
	for size in ([][2]int{{1, 100}, {100, 20}, {10_000, 1}}) {
		n := size[0]
		run(fmt.tprintf("insert_%d", n), size[1], &n, proc(input: rawptr) -> (took: int, sum: Sum) {
			n := (^int)(input)^
			s := app.Store{chats(100), messages("msg", 0, 1000, 100, .sent)}
			defer app.destroy_store(&s)
			return put_all(&s, messages("msg", 1000, 1000 + n, 100, .sent))
		})
		run(fmt.tprintf("update_%d", n), size[1], &n, proc(input: rawptr) -> (took: int, sum: Sum) {
			n := (^int)(input)^
			s := app.Store{chats(100), messages("msg", 0, max(1000, n), 100, .sent)}
			defer app.destroy_store(&s)
			return put_all(&s, messages("msg", 0, n, 100, .read, " (editada)"))
		})
	}
	for size in ([][2]int{{100, 20}, {1000, 5}, {10_000, 1}}) {
		n := size[0]
		run(fmt.tprintf("history_%d", n), size[1], &n, proc(input: rawptr) -> (took: int, sum: Sum) {
			n := (^int)(input)^
			s := app.Store{chats(100), messages("msg", 0, 1000, 100, .sent)}
			defer app.destroy_store(&s)
			old := messages("hist", 0, n, 1, .sent)
			append(&s.messages, ..old[:])
			delete(old)
			fresh := messages("hist", 0, n, 1, .read)
			from := time.tick_now()
			app.put_history(&s, "chat-0", fresh)
			took = since(from)
			return took, sum_store(&s)
		})
	}
}

put_all :: proc(s: ^app.Store, rows: [dynamic]app.Message) -> (took: int, sum: Sum) {
	from := time.tick_now()
	for m in rows {app.put_message(s, nil, m)}
	delete(rows)
	took = since(from)
	return took, sum_store(s)
}

// What the worker writes, in Odin. The app itself never encodes an event.
encode :: proc(event: $T) -> []byte {
	Envelope :: struct {
		v:          u32,
		command_id: Maybe(u64),
		event:      T,
	}
	bytes, err := json.marshal(Envelope{app.VERSION, nil, event}, app.ENCODING)
	assert(err == nil)
	return bytes
}

Snapshot :: struct {
	type:  string,
	chats: []app.Chat,
}
Messages :: struct {
	type, chat: string,
	messages:   []app.Message,
}
Message_Updated :: struct {
	type:      string,
	client_id: Maybe(string),
	message:   app.Message,
}

encoding :: proc() {
	run("json_encode_command", 2000, nil, proc(_: rawptr) -> (took: int, sum: Sum) {
		from := time.tick_now()
		bytes := app.encode_command(7, app.Send_Text{"chat-1", `Olá! "Café" às 10h?`, "local-7"})
		took = since(from)
		return took, sum_bytes(bytes)
	})
	decoding :: proc(input: rawptr) -> (took: int, sum: Sum) {
		from := time.tick_now()
		envelope, err := app.decode_event((^[]byte)(input)^)
		took = since(from)
		assert(err == .None)
		sum = SUM
		#partial switch e in envelope.event {
		case app.Snapshot:
			add_chats(&sum, e.chats[:])
		case app.Messages:
			add_messages(&sum, e.messages[:])
		case app.Message_Updated:
			add_messages(&sum, {e.message})
		}
		app.destroy_event(envelope.event)
		return
	}
	one := message("msg", 1, 100, .delivered)
	small := encode(Message_Updated{"message_updated", nil, one})
	run("json_decode_message", 2000, &small, decoding)

	rows := chats(1000)
	run("json_encode_chats_1000", 20, &rows, proc(input: rawptr) -> (took: int, sum: Sum) {
		from := time.tick_now()
		bytes := encode(Snapshot{"snapshot", (^[dynamic]app.Chat)(input)[:]})
		took = since(from)
		return took, sum_bytes(bytes)
	})
	large := encode(Snapshot{"snapshot", rows[:]})
	run("json_decode_chats_1000", 20, &large, decoding)

	history := messages("msg", 0, 10_000, 1, .read)
	run("json_encode_messages_10000", 2, &history, proc(input: rawptr) -> (took: int, sum: Sum) {
		from := time.tick_now()
		bytes := encode(Messages{"messages", "chat-0", (^[dynamic]app.Message)(input)[:]})
		took = since(from)
		return took, sum_bytes(bytes)
	})
	huge := encode(Messages{"messages", "chat-0", history[:]})
	run("json_decode_messages_10000", 2, &huge, decoding)
}

sum_bytes :: proc(bytes: []byte) -> Sum {
	sum := SUM
	add_text(&sum, string(bytes))
	delete(bytes)
	return sum
}

// Spins until the next event's bytes are here.
await :: proc(worker: u64) -> []byte {
	for {
		bytes, status := bridge.receive(worker)
		if status == .Ok {return bytes}
		if status != .Empty {ensure_ok(status)}
	}
}

round_trips :: proc(size, each: int) {
	worker, status := bridge.open(fmt.tprintf(`{{"v":1,"extra_chats":%d}}`, size - 5))
	ensure_ok(status)
	for _ in 0 ..< 2 {delete(await(worker))}
	parts: [5][dynamic]int
	for n in 0 ..< (WARM_UPS + ROUNDS) * each {
		from := time.tick_now()
		command := app.encode_command(u64(n + 1), app.Refresh{})
		ensure_ok(bridge.send(worker, command))
		delete(command)
		sent := time.tick_now()
		buffer, length: u64
		for {
			got := bridge.poll_event(worker, &buffer, &length)
			if got == .Ok {break}
			if got != .Empty {ensure_ok(got)}
		}
		answered := time.tick_now()
		bytes := make([]byte, int(length))
		ensure_ok(bridge.buffer_copy(buffer, raw_data(bytes), len(bytes)))
		bridge.buffer_free(buffer)
		copied := time.tick_now()
		envelope, err := app.decode_event(bytes)
		delete(bytes)
		done := time.tick_now()
		assert(err == .None && envelope.command_id == u64(n + 1) && len(envelope.event.(app.Snapshot).chats) == size)
		app.destroy_event(envelope.event)
		if n < WARM_UPS * each {continue}
		append(&parts[0], int(time.tick_diff(from, done)))
		append(&parts[1], int(time.tick_diff(from, sent)))
		append(&parts[2], int(time.tick_diff(sent, answered)))
		append(&parts[3], int(time.tick_diff(answered, copied)))
		append(&parts[4], int(time.tick_diff(copied, done)))
	}
	for suffix, ix in ([5]string{"", "_send", "_wait", "_copy", "_decode"}) {
		latency(fmt.tprintf("rt_%d%s", size, suffix), parts[ix][:])
		delete(parts[ix])
	}
	ensure_ok(bridge.destroy(worker))
}

ffi :: proc() {
	run("null_call", 1, nil, proc(_: rawptr) -> (took: int, sum: Sum) {
		from := time.tick_now()
		for _ in 0 ..< 1_000_000 {sum += Sum(bridge.abi_version())}
		return since(from), sum
	})
	round_trips(5, 500)
	round_trips(1000, 30)

	run("flood", 1, nil, proc(_: rawptr) -> (took: int, sum: Sum) {
		worker, status := bridge.open("")
		ensure_ok(status)
		accepted := 0
		last := time.tick_now()
		for since(last) < 100_000_000 {
			command := app.encode_command(u64(accepted + 1), app.Refresh{})
			status = bridge.send(worker, command)
			delete(command)
			if status == .Ok {
				accepted += 1
				last = time.tick_now()
			} else if status != .Err_Busy {
				ensure_ok(status)
			}
		}
		from := time.tick_now()
		for next := 1; next <= accepted; {
			envelope, polled := bridge.poll(worker)
			if polled == .Empty {continue}
			ensure_ok(polled)
			if id, ok := envelope.command_id.?; ok {
				assert(id == u64(next), "an answer is missing or out of order")
				next += 1
			}
			app.destroy_event(envelope.event)
		}
		took = since(from)
		ensure_ok(bridge.destroy(worker))
		return took, Sum(accepted)
	})

	run("burst_1000", 1, nil, proc(_: rawptr) -> (took: int, sum: Sum) {
		worker, status := bridge.open(`{"v":1,"delivery_delay_ms":0}`)
		ensure_ok(status)
		s := new(app.State)
		defer free(s)
		defer app.destroy_state(s)
		for len(s.store.chats) == 0 {bridge.sync(s, worker)}
		from := time.tick_now()
		sent, delivered := 0, 0
		for delivered < 1000 {
			for sent < 1000 {
				text := fmt.tprintf("%s %d", TEXTS[sent % 8], sent)
				command := app.encode_command(u64(sent + 1), app.Send_Text{"demo-bob", text, "none"})
				status = bridge.send(worker, command)
				delete(command)
				if status == .Err_Busy {break}
				ensure_ok(status)
				sent += 1
			}
			for {
				envelope, polled := bridge.poll(worker)
				if polled == .Empty {break}
				ensure_ok(polled)
				if e, ok := envelope.event.(app.Message_Updated); ok && e.message.delivery == .delivered {delivered += 1}
				app.apply(s, envelope)
			}
		}
		took = since(from)
		ensure_ok(bridge.destroy(worker))
		return took, sum_store(&s.store)
	})
}

// The window's contents without the window: what microui decides to draw.
frames :: proc() {
	ctx := new(mu.Context)
	mu.init(ctx)
	app.init_view(ctx)
	ctx.text_width = proc(_: mu.Font, text: string) -> i32 {return i32(strings.rune_count(text)) * 8}
	ctx.text_height = proc(_: mu.Font) -> i32 {return 18}
	ctx.style.size.y = 18
	s := new(app.State)
	s.link = .Ready
	s.store = {chats(1000), messages("hist", 0, 20, 1, .read)}
	s.selected = strings.clone("chat-0")
	took: [dynamic]int
	for n in 0 ..< (WARM_UPS + ROUNDS) * 20 {
		from := time.tick_now()
		app.view(ctx, s, 980, 620)
		if n >= WARM_UPS * 20 {append(&took, since(from))}
		free_all(context.temp_allocator)
	}
	command: ^mu.Command
	texts := 0
	for variant in mu.next_command_iterator(ctx, &command) {
		if _, ok := variant.(^mu.Command_Text); ok {texts += 1}
	}
	assert(texts > 50, "the list and the messages were not drawn")
	latency("frame_1000", took[:])
}

resident :: proc() -> int {
	text, err := os.read_entire_file("/proc/self/statm", context.temp_allocator)
	if err != nil {return 0}
	fields := strings.fields(string(text), context.temp_allocator)
	pages, _ := strconv.parse_int(fields[1])
	return pages * 4096
}

main :: proc() {
	before := resident()
	s := app.Store {
		chats = chats(100_000),
	}
	value("memory_100000_chats", resident() - before)
	app.destroy_store(&s)
	logic()
	encoding()
	ffi()
	frames()
}
