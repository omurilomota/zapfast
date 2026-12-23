// Odin calling the Rust library for real: linked in, with its worker thread.
package bridge

import "core:fmt"
import "core:testing"
import "core:time"

import app "../zapfast"

@(private = "file")
opened :: proc(t: ^testing.T, config := "") -> u64 {
	bridge, status := open(config)
	testing.expect_value(t, status, Status.Ok)
	return bridge
}

// Runs turns until `done`, or fails after five seconds.
@(private = "file")
until :: proc(t: ^testing.T, s: ^app.State, bridge: u64, done: proc(s: ^app.State) -> bool, loc := #caller_location) {
	for _ in 0 ..< 5000 {
		sync(s, bridge)
		if done(s) {return}
		time.sleep(time.Millisecond)
	}
	testing.fail_now(t, "nothing happened for five seconds", loc)
}

@(private = "file")
is_ready :: proc(s: ^app.State) -> bool {return s.link == .Ready && len(s.store.chats) > 0}

@(test)
the_smallest_call_and_a_refused_configuration :: proc(t: ^testing.T) {
	testing.expect_value(t, abi_version(), 1)
	_, status := open(`{"v":9}`)
	testing.expect_value(t, status, Status.Err_Protocol)
}

@(test)
the_whole_workflow_runs_over_the_rust_worker :: proc(t: ^testing.T) {
	bridge := opened(t, `{"v":1,"delivery_delay_ms":5}`)
	s := new(app.State)
	defer free(s)
	defer app.destroy_state(s)
	until(t, s, bridge, is_ready)
	testing.expect_value(t, len(s.store.chats), 5)
	testing.expect_value(t, app.total_unread(&s.store), 8)

	app.select_chat(s, "demo-bob")
	until(t, s, bridge, proc(s: ^app.State) -> bool {return len(s.store.messages) == 2})
	app.set_text(&s.draft, `olá from "Odin" 👋`)
	app.send_draft(s)
	testing.expect_value(t, s.store.messages[2].delivery, app.Delivery.sending)
	until(t, s, bridge, proc(s: ^app.State) -> bool {return s.store.messages[2].delivery == .delivered})
	testing.expect_value(t, len(s.store.messages), 3)
	testing.expect_value(t, s.store.messages[2].text, `olá from "Odin" 👋`)
	testing.expect_value(t, s.store.messages[2].id[:5], "mock-")
	rows := app.visible_chats(&s.store, .All, "")
	defer delete(rows)
	testing.expect_value(t, s.store.chats[rows[0]].id, "demo-bob")
	testing.expect(t, !app.is_waiting(s))
	testing.expect_value(t, destroy(bridge), Status.Ok)
}

@(test)
a_refused_command_comes_back_as_an_error :: proc(t: ^testing.T) {
	bridge := opened(t)
	s := new(app.State)
	defer free(s)
	defer app.destroy_state(s)
	until(t, s, bridge, is_ready)
	command := app.encode_command(41, app.Select_Chat{"missing"})
	defer delete(command)
	testing.expect_value(t, send(bridge, command), Status.Ok)
	until(t, s, bridge, proc(s: ^app.State) -> bool {return s.notice != ""})
	testing.expect_value(t, s.notice, "This chat no longer exists.")
	testing.expect_value(t, s.link, app.Link.Ready)
	testing.expect_value(t, send(bridge, transmute([]byte)string("nonsense")), Status.Err_Protocol)
	testing.expect_value(t, destroy(bridge), Status.Ok)
}

@(test)
a_stopped_worker_closes_the_link_and_a_closed_handle_is_refused :: proc(t: ^testing.T) {
	bridge := opened(t)
	s := new(app.State)
	defer free(s)
	defer app.destroy_state(s)
	until(t, s, bridge, is_ready)
	testing.expect_value(t, shutdown(bridge), Status.Ok)
	until(t, s, bridge, proc(s: ^app.State) -> bool {return s.link == .Closed})
	refresh := app.encode_command(1, app.Refresh{})
	defer delete(refresh)
	testing.expect_value(t, send(bridge, refresh), Status.Err_Closed)
	testing.expect_value(t, destroy(bridge), Status.Ok)
	testing.expect_value(t, destroy(bridge), Status.Err_Handle)
	testing.expect_value(t, send(bridge, refresh), Status.Err_Handle)
	s.link = .Ready
	testing.expect(t, sync(s, bridge) && s.notice != "" && s.link == .Closed)
}

@(test)
workers_are_separate_and_leave_nothing_behind :: proc(t: ^testing.T) {
	one := opened(t)
	two := opened(t, `{"v":1,"extra_chats":7}`)
	a, b := new(app.State), new(app.State)
	defer {
		app.destroy_state(a)
		app.destroy_state(b)
		free(a)
		free(b)
	}
	until(t, a, one, is_ready)
	until(t, b, two, is_ready)
	testing.expect_value(t, len(a.store.chats), 5)
	testing.expect_value(t, len(b.store.chats), 12)
	testing.expect_value(t, destroy(one), Status.Ok)
	refresh := app.encode_command(1, app.Refresh{})
	defer delete(refresh)
	testing.expect_value(t, send(two, refresh), Status.Ok)
	testing.expect_value(t, destroy(two), Status.Ok)
	for n in 0 ..< 50 {
		bridge, status := open("")
		testing.expectf(t, status == .Ok && send(bridge, refresh) == .Ok && destroy(bridge) == .Ok, "%s", fmt.tprint("life", n))
	}
}
