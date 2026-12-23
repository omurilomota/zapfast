// The Rust worker as seen from Odin: a handle, events copied into Odin's own
// memory, and one turn between it and the window. The contract is
// `blood-migration/bridge/zapfast_bridge.h`, unchanged.
package bridge

import app "../zapfast"

when ODIN_OS == .Windows {
	foreign import lib {"../../../blood-migration/bridge/rust/target/release/zapfast_bridge.lib", "system:Ws2_32.lib", "system:Userenv.lib", "system:Ntdll.lib", "system:Bcrypt.lib", "system:Advapi32.lib"}
} else when ODIN_OS == .Linux {
	foreign import lib {"../../../blood-migration/bridge/rust/target/release/libzapfast_bridge.a", "system:gcc_s", "system:pthread", "system:dl", "system:m"}
} else {
	foreign import lib "../../../blood-migration/bridge/rust/target/release/libzapfast_bridge.a"
}

Status :: enum i32 {
	Ok            = 0,
	Empty         = 1,
	Err_Handle    = -1,
	Err_Argument  = -2,
	Err_Too_Large = -3,
	Err_Protocol  = -4,
	Err_Busy      = -5,
	Err_Closed    = -6,
	Err_Timeout   = -7,
	Err_Panic     = -8,
	Err_Internal  = -9,
}

MAX_EVENT_BYTES :: 16777216
// Events folded in per turn, so a flood cannot hold up drawing.
EVENTS_PER_TURN :: 64

// None waits for the worker except `destroy`.
@(default_calling_convention = "c", link_prefix = "zfb_")
foreign lib {
	abi_version :: proc() -> u32 ---
	create :: proc(config: [^]byte, config_len: uint, out_bridge: ^u64) -> Status ---
	send_command :: proc(bridge: u64, command: [^]byte, command_len: uint) -> Status ---
	poll_event :: proc(bridge: u64, out_buffer, out_len: ^u64) -> Status ---
	buffer_copy :: proc(buffer: u64, dst: [^]byte, capacity: uint) -> Status ---
	buffer_free :: proc(buffer: u64) -> Status ---
	shutdown :: proc(bridge: u64) -> Status ---
	destroy :: proc(bridge: u64) -> Status ---
}

// Starts a synthetic worker. `config` is JSON, or empty for the defaults. The
// caller passes the handle to `destroy`; every later use of it is refused.
open :: proc(config: string) -> (bridge: u64, status: Status) {
	if abi_version() != app.VERSION {return 0, .Err_Protocol}
	status = create(raw_data(config), len(config), &bridge)
	return
}

send :: proc(bridge: u64, json: []byte) -> Status {
	return send_command(bridge, raw_data(json), len(json))
}

// Copies the next event out without waiting. The caller deletes the bytes.
receive :: proc(bridge: u64) -> (bytes: []byte, status: Status) {
	buffer, length: u64
	poll_event(bridge, &buffer, &length) or_return
	defer buffer_free(buffer)
	if length > MAX_EVENT_BYTES {return nil, .Err_Protocol}
	bytes = make([]byte, int(length))
	status = buffer_copy(buffer, raw_data(bytes), len(bytes))
	if status != .Ok {
		delete(bytes)
		bytes = nil
	}
	return
}

// Takes the next event without waiting. The caller owns it.
poll :: proc(bridge: u64) -> (envelope: app.Event_Envelope, status: Status) {
	bytes := receive(bridge) or_return
	defer delete(bytes)
	err: app.Decode_Error
	envelope, err = app.decode_event(bytes)
	if err != .None {status = .Err_Protocol}
	return
}

// One turn between the window and the worker: sends what the interface queued,
// then folds in what arrived. Returns whether the state changed. Never waits.
sync :: proc(s: ^app.State, bridge: u64) -> (changed: bool) {
	if s.link == .Closed {return false}
	for out in s.outbox {
		status := send(bridge, out.json)
		delete(out.json)
		if status != .Ok {
			app.undelivered(s, out.id, status_text(status))
			changed = true
		}
	}
	clear(&s.outbox)
	for _ in 0 ..< EVENTS_PER_TURN {
		envelope, status := poll(bridge)
		#partial switch status {
		case .Ok:
			app.apply(s, envelope)
		case .Empty:
			return changed
		case .Err_Closed:
			s.link = .Closed
			return true
		case:
			s.notice = status_text(status)
			// A bad event was consumed; anything else would fail forever.
			if status != .Err_Protocol {s.link = .Closed}
			return true
		}
		changed = true
	}
	return
}

@(private)
status_text :: proc(status: Status) -> string {
	#partial switch status {
	case .Err_Busy:
		return "The backend is busy. Try again."
	case .Err_Closed:
		return "The backend has stopped."
	case .Err_Protocol:
		return "The backend speaks another version."
	}
	return "The backend refused the request."
}
