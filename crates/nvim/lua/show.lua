
-- `lines` and `marks` are those from the line `from` on; the line numbers
-- are those after removing the first `removed` lines.
local lines, marks, cur, follow, background, from, removed = ...
local b = vim.g.tsumugi_buf
if not (b and vim.api.nvim_buf_is_valid(b)) then
  return
end
-- The focused window may be a plugin's picker over the console.
local w = vim.api.nvim_get_current_win()
if vim.api.nvim_win_get_buf(w) ~= b then
  local shown = vim.fn.bufwinid(b)
  if shown == -1 then
    vim.api.nvim_win_set_buf(w, b)
  else
    w = shown
  end
end
local ns = vim.api.nvim_create_namespace("tsumugi_console")
local was = vim.api.nvim_win_get_cursor(w)
local view = vim.api.nvim_win_call(w, vim.fn.winsaveview)
local anchor
if removed > 0 then
  view.lnum = math.max(1, view.lnum - removed)
  view.topline = math.max(1, view.topline - removed)
  local mode = vim.fn.mode()
  if w == vim.api.nvim_get_current_win() and (mode == "v" or mode == "V" or mode == "\22") then
    anchor = vim.fn.getpos("v")
    anchor[2] = math.max(1, anchor[2] - removed)
  end
end
vim.bo[b].modifiable = true
if removed > 0 then
  vim.api.nvim_buf_clear_namespace(b, ns, 0, removed)
  vim.api.nvim_buf_set_lines(b, 0, removed, true, {})
end
vim.api.nvim_buf_clear_namespace(b, ns, from, -1)
vim.api.nvim_buf_set_lines(b, from, -1, false, lines)
vim.bo[b].modifiable = false
-- Index by absolute row so a head cut touches only the discarded marks.
-- A colour may still be in use after its first mark has scrolled away.
local state = package.loaded["tsumugi.looks"]
if not state or from == 0 then
  state = { first = 0, limit = 0, rows = {}, looks = {} }
  package.loaded["tsumugi.looks"] = state
end
local looks = state.looks
local function forget(first, limit)
  for row = first, limit - 1 do
    local groups = state.rows[row]
    if groups then
      for _, group in ipairs(groups) do
        local entry = looks[group]
        entry.count = entry.count - 1
        if entry.count == 0 then
          looks[group] = nil
        end
      end
      state.rows[row] = nil
    end
  end
end
forget(state.first, state.first + removed)
state.first = state.first + removed
forget(state.first + from, state.limit)
state.limit = state.first + from + #lines
for _, m in ipairs(marks) do
  local row, group = state.first + m[1], m[4]
  local groups = state.rows[row] or {}
  state.rows[row] = groups
  groups[#groups + 1] = group
  if not looks[group] then
    looks[group] = {
      count = 0,
      look = {
        fg = m[5],
        bg = m[6] ~= "" and m[6] or nil,
        bold = m[7],
        italic = m[8],
        sp = m[10] ~= "" and m[10] or nil,
      },
    }
    if m[9] ~= "" then
      looks[group].look[m[9]] = true
    end
  end
  looks[group].count = looks[group].count + 1
end
-- The console's background is the reader window's alone; the colour scheme's
-- `Normal` stays as the configuration set it. Its text colour is taken again
-- whenever the colour scheme or the theme's background changes it, or text
-- shown before the window told the theme would keep the other theme's colour.
-- `Normal` is read by its own id: in this window `nvim_get_hl` and
-- `synIDtrans` answer with `TsumugiConsole` itself, which would keep the
-- colour first taken for good.
local function console()
  local fg = vim.fn.synIDattr(vim.fn.hlID("Normal"), "fg#")
  vim.api.nvim_set_hl(0, "TsumugiConsole", {
    bg = background,
    fg = fg ~= "" and fg or nil,
  })
  for group, entry in pairs(looks) do
    -- A cleared group still exists, as `:colorscheme` leaves each it clears.
    if vim.tbl_isempty(vim.api.nvim_get_hl(0, { name = group })) then
      vim.api.nvim_set_hl(0, group, entry.look)
    end
  end
end
console()
vim.api.nvim_create_autocmd({ "ColorScheme", "OptionSet" }, {
  group = vim.api.nvim_create_augroup("tsumugi_console_colours", { clear = true }),
  callback = function(ev)
    if ev.event == "ColorScheme" or ev.match == "background" then
      console()
    end
  end,
})
vim.wo[w].winhighlight = "Normal:TsumugiConsole"
for _, m in ipairs(marks) do
  pcall(vim.api.nvim_buf_set_extmark, b, ns, m[1], m[2], { end_col = m[3], hl_group = m[4] })
end
vim.api.nvim_win_call(w, function()
  if follow then
    vim.api.nvim_win_set_cursor(w, { cur[1] + 1, cur[2] })
  else
    local n = vim.api.nvim_buf_line_count(b)
    -- Neovim adjusts buffer marks, but the active Visual anchor is separate.
    if anchor and vim.fn.line("v") ~= anchor[2] then
      vim.cmd("normal! o")
      vim.fn.setpos(".", anchor)
      vim.cmd("normal! o")
    end
    vim.fn.winrestview(view)
    vim.api.nvim_win_set_cursor(w, { math.min(view.lnum, n), was[2] })
  end
  if vim.g.tsumugi_view then
    vim.g.tsumugi_view()
  end
end)
