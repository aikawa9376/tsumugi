local lines = ...
-- The prompt's own buffer, shown again if `:e` or `:help` left it.
local b = vim.g.tsumugi_buf
if not (b and vim.api.nvim_buf_is_valid(b)) then
  b = vim.api.nvim_get_current_buf()
elseif vim.api.nvim_get_current_buf() ~= b then
  vim.api.nvim_win_set_buf(0, b)
end
local cur = vim.api.nvim_buf_get_lines(b, 0, -1, false)
local prompt = require("tsumugi.prompt")
if #cur == 1 and cur[1] == "" then
  return prompt.replace(lines)
end
return prompt.edit(vim.api.nvim_buf_set_lines, b, -1, -1, false, lines)
