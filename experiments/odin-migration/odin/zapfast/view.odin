// The window's contents, drawn with microui. Nothing here touches a window or a
// GPU, so tests run it too. The list and the history draw only the rows in
// view, which microui leaves to the caller.
package zapfast

import "core:fmt"
import "core:hash"
import textedit "core:text/edit"
import mu "vendor:microui"

LIST_WIDTH :: 300
CHAT_HEIGHT :: 44
// Older messages stay in the store but are not laid out: microui has no list
// that measures rows of different heights only when they come into view.
SHOWN_MESSAGES :: 200

// Prepares microui. Its text fields need an allocator for their undo history:
// without one, dev-2026-12 crashes on the first key (odin-lang/Odin c1aaac6d,
// two days newer than that release, fixes it).
init_view :: proc(ctx: ^mu.Context) {
	textedit.init(&ctx.textbox_state, context.allocator, context.allocator)
}

destroy_view :: proc(ctx: ^mu.Context) {
	textedit.destroy(&ctx.textbox_state)
}

// Draws one frame of `width` x `height` and applies what the user did in it.
// `open` is always true: the window has no way of its own to close.
view :: proc(ctx: ^mu.Context, s: ^State, width, height: i32) -> (open: bool) {
	mu.begin(ctx)
	defer mu.end(ctx)
	mu.get_container(ctx, "root").rect = {0, 0, width, height}
	mu.begin_window(ctx, "root", {}, {.NO_TITLE, .NO_CLOSE, .NO_RESIZE, .NO_SCROLL}) or_return
	defer mu.end_window(ctx)

	mu.layout_row(ctx, {160, 160, -80, -1})
	mu.label(ctx, "ZapFast × Odin")
	mu.label(ctx, link_text(s.link))
	mu.label(ctx, fmt.tprintf("%d unread", total_unread(&s.store)))
	if .SUBMIT in mu.button(ctx, "Quit") {s.quit = true}
	if s.notice != "" {
		mu.layout_row(ctx, {-90, -1})
		mu.label(ctx, s.notice)
		if .SUBMIT in mu.button(ctx, "Dismiss") {s.notice = ""}
	}
	mu.layout_row(ctx, {LIST_WIDTH, -1}, -1)
	if mu.layout_column(ctx) {view_list(ctx, s)}
	if mu.layout_column(ctx) {view_chat(ctx, s)}
	return true
}

@(private)
view_list :: proc(ctx: ^mu.Context, s: ^State) {
	mu.layout_row(ctx, {60, -1})
	mu.label(ctx, "Search")
	mu.textbox(ctx, s.query.bytes[:], &s.query.len)
	mu.layout_row(ctx, {71, 71, 71, -1})
	for filter in Chat_Filter {
		if .SUBMIT in mu.button(ctx, filter == s.filter ? marked(filter) : fmt.tprint(filter)) {
			s.filter = filter
		}
	}
	mu.layout_row(ctx, {-1}, -1)
	mu.begin_panel(ctx, "chats")
	defer mu.end_panel(ctx)
	rows := visible_chats(&s.store, s.filter, text_of(&s.query))
	defer delete(rows)
	if len(rows) == 0 {
		mu.layout_row(ctx, {-1})
		mu.label(ctx, len(s.store.chats) == 0 ? "No chats yet." : "No chats match.")
		return
	}
	panel := mu.get_current_container(ctx)
	step := CHAT_HEIGHT + ctx.style.spacing
	first := clamp(int(panel.scroll.y / step), 0, len(rows) - 1)
	last := min(first + int(panel.body.h / step) + 2, len(rows))
	space(ctx, i32(first) * step)
	picked := -1
	for ix in rows[first:last] {
		mu.layout_row(ctx, {-1}, CHAT_HEIGHT)
		if chat_row(ctx, s.store.chats[ix], s.store.chats[ix].id == s.selected) {picked = ix}
	}
	space(ctx, i32(len(rows) - last) * step)
	if picked >= 0 {select_chat(s, s.store.chats[picked].id)}
}

// Leaves room for rows out of view, `height` counting the gap after them.
@(private)
space :: proc(ctx: ^mu.Context, height: i32) {
	if height <= 0 {return}
	mu.layout_row(ctx, {-1}, height - ctx.style.spacing)
	mu.layout_next(ctx)
}

@(private)
chat_row :: proc(ctx: ^mu.Context, c: Chat, open: bool) -> (clicked: bool) {
	id := mu.get_id(ctx, c.id)
	r := mu.layout_next(ctx)
	mu.update_control(ctx, id, r)
	if open || ctx.hover_id == id {mu.draw_control_frame(ctx, id, r, .BUTTON)}
	top := mu.Rect{r.x, r.y + 2, r.w - 30, r.h / 2}
	mu.draw_control_text(ctx, c.name, top, .TITLE_TEXT)
	if c.unread > 0 {
		mu.draw_control_text(ctx, fmt.tprint(c.unread), {r.x + r.w - 30, r.y + 2, 30, r.h / 2}, .TITLE_TEXT, {.ALIGN_RIGHT})
	}
	mu.draw_control_text(ctx, c.preview, {r.x, r.y + r.h / 2, r.w, r.h / 2 - 2}, .TEXT)
	return ctx.mouse_pressed_bits == {.LEFT} && ctx.focus_id == id
}

@(private)
view_chat :: proc(ctx: ^mu.Context, s: ^State) {
	at, open := find_chat(&s.store, s.selected)
	mu.layout_row(ctx, {-1})
	if !open {
		mu.label(ctx, "Choose a chat to read it.")
		return
	}
	mu.label(ctx, s.store.chats[at].name)
	line := ctx.text_height(ctx.style.font)
	mu.layout_row(ctx, {-1}, -(line + ctx.style.padding * 2 + ctx.style.spacing + 1))
	view_history(ctx, s)
	if s.store.chats[at].kind == .channel {
		mu.layout_row(ctx, {-1})
		mu.label(ctx, "Only its owner can post in this channel.")
		return
	}
	mu.layout_row(ctx, {-80, -1})
	send := .SUBMIT in mu.textbox(ctx, s.draft.bytes[:], &s.draft.len)
	composer := ctx.last_id
	if .SUBMIT in mu.button(ctx, "Send") {send = true}
	if send {
		send_draft(s)
		mu.set_focus(ctx, composer)
	}
}

@(private)
view_history :: proc(ctx: ^mu.Context, s: ^State) {
	// Another chat is another panel, with a scroll position of its own.
	mu.push_id(ctx, uintptr(hash.fnv64a(transmute([]byte)s.selected)))
	defer mu.pop_id(ctx)
	mu.begin_panel(ctx, "history")
	defer mu.end_panel(ctx)
	if s.follow > 0 {
		// Clamped to the content's height, which a new row changes a frame late.
		mu.get_current_container(ctx).scroll.y = max(i32) / 2
		s.follow -= 1
	}
	rows := messages_in(&s.store, s.selected)
	defer delete(rows)
	if len(rows) == 0 {
		mu.layout_row(ctx, {-1})
		mu.label(ctx, "No messages here yet.")
	}
	for ix in rows[max(0, len(rows) - SHOWN_MESSAGES):] {
		m := s.store.messages[ix]
		mu.layout_row(ctx, {m.from_me ? 160 : 1, m.from_me ? -1 : -160}, 1)
		mu.layout_next(ctx)
		if mu.layout_column(ctx) {
			mu.layout_row(ctx, {-1})
			mu.label(ctx, m.from_me ? fmt.tprintf("You · %s", delivery_text(m.delivery)) : m.sender)
			mu.text(ctx, m.text)
		}
	}
}

@(private)
marked :: proc(filter: Chat_Filter) -> string {return fmt.tprintf("[%v]", filter)}

@(private)
link_text :: proc(link: Link) -> string {
	switch link {
	case .Connecting:
		return "Connecting"
	case .Ready:
		return "Backend ready"
	case .Closed:
		return "Disconnected"
	}
	return ""
}
