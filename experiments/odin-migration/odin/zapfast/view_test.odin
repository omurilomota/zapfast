package zapfast

import "core:fmt"
import "core:strings"
import "core:testing"
import mu "vendor:microui"

@(private = "file")
Scene :: struct {
	ctx: ^mu.Context,
	s:   State,
}

@(private = "file")
open_scene :: proc() -> (scene: ^Scene) {
	scene = new(Scene)
	scene.ctx = new_context()
	scene.s = {link = .Ready, store = sample()}
	draw(scene)
	return
}

@(private = "file")
close_scene :: proc(scene: ^Scene) {
	destroy_state(&scene.s)
	destroy_view(scene.ctx)
	free(scene.ctx)
	free(scene)
}

// Every character is 8 wide, so positions do not depend on a font.
new_context :: proc() -> ^mu.Context {
	ctx := new(mu.Context)
	mu.init(ctx)
	init_view(ctx)
	ctx.text_width = proc(_: mu.Font, str: string) -> i32 {return i32(strings.rune_count(str)) * 8}
	ctx.text_height = proc(_: mu.Font) -> i32 {return 18}
	ctx.style.size.y = 18
	return ctx
}

@(private = "file")
draw :: proc(scene: ^Scene) {view(scene.ctx, &scene.s, 980, 620)}

// Where some text was last drawn.
@(private = "file")
find :: proc(scene: ^Scene, text: string) -> (at: mu.Vec2, found: bool) {
	command: ^mu.Command
	for variant in mu.next_command_iterator(scene.ctx, &command) {
		if c, ok := variant.(^mu.Command_Text); ok && c.str == text {return c.pos, true}
	}
	return
}

@(private = "file")
click :: proc(t: ^testing.T, scene: ^Scene, text: string, offset := i32(0)) {
	at, found := find(scene, text)
	testing.expectf(t, found, "%q is not on screen", text)
	x, y := at.x + 4 + offset, at.y + 4
	mu.input_mouse_move(scene.ctx, x, y)
	draw(scene)
	mu.input_mouse_down(scene.ctx, x, y, .LEFT)
	draw(scene)
	mu.input_mouse_up(scene.ctx, x, y, .LEFT)
	draw(scene)
}

@(private = "file")
shown :: proc(scene: ^Scene, text: string) -> bool {
	_, found := find(scene, text)
	return found
}

@(test)
a_chat_is_opened_read_and_answered :: proc(t: ^testing.T) {
	scene := open_scene()
	defer close_scene(scene)
	testing.expect(t, shown(scene, "7 unread") && shown(scene, "Choose a chat to read it."))
	click(t, scene, "Team")
	testing.expect_value(t, scene.s.selected, "team")
	testing.expect(t, shown(scene, "2 unread") && shown(scene, "No messages here yet."))
	testing.expect_value(t, string(scene.s.outbox[0].json), `{"v":1,"id":1,"command":{"type":"select_chat","chat":"team"}}`)

	click(t, scene, "Send", -200)
	mu.input_text(scene.ctx, "olá, tudo bem?")
	draw(scene)
	testing.expect_value(t, text_of(&scene.s.draft), "olá, tudo bem?")
	mu.input_key_down(scene.ctx, .RETURN)
	draw(scene)
	mu.input_key_up(scene.ctx, .RETURN)
	draw(scene)
	testing.expect_value(t, scene.s.draft.len, 0)
	testing.expect(t, shown(scene, "olá, tudo bem?") && shown(scene, "You · Sending"))
	testing.expect_value(t, len(scene.s.outbox), 2)

	// The composer keeps the focus for the next message.
	mu.input_text(scene.ctx, "x")
	draw(scene)
	testing.expect_value(t, text_of(&scene.s.draft), "x")
}

@(test)
search_and_filters_narrow_what_is_shown :: proc(t: ^testing.T) {
	scene := open_scene()
	defer close_scene(scene)
	set_text(&scene.s.query, "ATÉ")
	draw(scene)
	testing.expect(t, shown(scene, "Alice") && !shown(scene, "Bob"))
	set_text(&scene.s.query, "nobody")
	draw(scene)
	testing.expect(t, shown(scene, "No chats match."))
	scene.s.query.len = 0
	click(t, scene, "Groups")
	testing.expect(t, shown(scene, "[Groups]") && shown(scene, "Team") && !shown(scene, "Alice"))
}

@(test)
channels_cannot_be_answered_and_removed_chats_close :: proc(t: ^testing.T) {
	scene := open_scene()
	defer close_scene(scene)
	click(t, scene, "News")
	testing.expect(t, shown(scene, "Only its owner can post in this channel.") && !shown(scene, "Send"))
	set_text(&scene.s.draft, "half written")
	apply(&scene.s, {event = Snapshot{}})
	draw(scene)
	testing.expect_value(t, scene.s.selected, "")
	testing.expect_value(t, scene.s.draft.len, 0)
	testing.expect(t, shown(scene, "No chats yet."))
}

@(test)
a_long_list_draws_only_what_is_in_view :: proc(t: ^testing.T) {
	scene := open_scene()
	defer close_scene(scene)
	for ix in 0 ..< 1000 {
		append(
			&scene.s.store.chats,
			Chat {
				id = fmt.aprintf("many-%d", ix),
				name = fmt.aprintf("Many %d", ix),
				last_activity = i64(-ix),
				preview = strings.clone("p"),
			},
		)
	}
	draw(scene)
	testing.expect(t, shown(scene, "Many 0") && !shown(scene, "Many 500"))
	mu.input_mouse_move(scene.ctx, 100, 300)
	draw(scene)
	mu.input_scroll(scene.ctx, 0, 48 * 504)
	draw(scene)
	draw(scene)
	testing.expect(t, shown(scene, "Many 500") && !shown(scene, "Many 0"))
	mu.input_scroll(scene.ctx, 0, max(i32) / 2)
	draw(scene)
	draw(scene)
	testing.expect(t, shown(scene, "Many 999"))
}

@(test)
errors_are_shown_and_mark_only_what_was_refused :: proc(t: ^testing.T) {
	scene := open_scene()
	defer close_scene(scene)
	s := &scene.s
	select_chat(s, "bob")
	for text in ([]string{"refused", "in doubt"}) {
		set_text(&s.draft, text)
		send_draft(s)
	}
	apply(s, {2, Failed{.text_too_long}})
	apply(s, {3, Failed{.unconfirmed}})
	draw(scene)
	testing.expect_value(t, s.store.messages[0].delivery, Delivery.failed)
	testing.expect_value(t, s.store.messages[1].delivery, Delivery.sending)
	testing.expect(t, shown(scene, "The backend did not confirm the message. It may have been sent."))
	testing.expect(t, !is_waiting(s))
	apply(s, {event = Stopped{}})
	set_text(&s.draft, "kept")
	send_draft(s)
	testing.expect_value(t, text_of(&s.draft), "kept")
}

// `scripts/run.sh` aims at these points in the real window.
@(test)
the_script_that_uses_the_window_aims_right :: proc(t: ^testing.T) {
	scene := open_scene()
	defer close_scene(scene)
	press :: proc(scene: ^Scene, x, y: i32) {
		mu.input_mouse_move(scene.ctx, x, y)
		draw(scene)
		mu.input_mouse_down(scene.ctx, x, y, .LEFT)
		draw(scene)
		mu.input_mouse_up(scene.ctx, x, y, .LEFT)
		draw(scene)
	}
	press(scene, 150, 165)
	rows := visible_chats(&scene.s.store, .All, "")
	defer delete(rows)
	testing.expect_value(t, scene.s.selected, scene.s.store.chats[rows[1]].id)
	press(scene, 600, 598)
	mu.input_text(scene.ctx, "hi")
	draw(scene)
	testing.expect_value(t, text_of(&scene.s.draft), "hi")
	// Shorter than a frame: down and up arrive together.
	mu.input_mouse_move(scene.ctx, 940, 18)
	draw(scene)
	mu.input_mouse_down(scene.ctx, 940, 18, .LEFT)
	mu.input_mouse_up(scene.ctx, 940, 18, .LEFT)
	draw(scene)
	testing.expect(t, scene.s.quit)
}
