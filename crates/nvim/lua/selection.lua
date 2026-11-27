-- The visual selection, for the window to copy, with visual mode left; cut,
-- the selection is deleted besides. Outside visual mode there is none.
local cut = ...
local mode = vim.fn.mode()
if mode ~= "v" and mode ~= "V" and mode ~= "\22" then
  return vim.NIL
end
local lines = vim.fn.getregion(vim.fn.getpos("v"), vim.fn.getpos("."), { type = mode })
local text = table.concat(lines, "\n")
-- Lines are copied whole, ending as Vim's own linewise yank does.
if mode == "V" then
  text = text .. "\n"
end
-- Vim's own `d` and Escape, not whatever the user mapped them to.
vim.api.nvim_feedkeys(cut and "d" or vim.keycode("<Esc>"), "nx", false)
return text
