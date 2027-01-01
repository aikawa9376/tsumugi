-- Run by `--cmd`, before the configuration, in every Neovim Tsumugi starts:
-- `role` and `follow` are locals the command declares above this.
vim.g.tsumugi = true
vim.g.tsumugi_role = role
-- Read by the colorscheme, which then keeps itself applied.
_G.tsumugi_follow = follow

local site = vim.env.TSUMUGI_NVIM_SITE
if not site or site == '' then
  return
end
local function found()
  vim.opt.runtimepath:append(site)
end
local group = vim.api.nvim_create_augroup('tsumugi_site', {})
-- Only as it is asked for: a plugin manager resets 'runtimepath' in the
-- configuration, which runs after this.
vim.api.nvim_create_autocmd('ColorSchemePre', { group = group, pattern = 'tsumugi', callback = found })
vim.api.nvim_create_autocmd('VimEnter', {
  group = group,
  once = true,
  callback = function()
    found()
    if follow then
      -- Scheduled to come after the configuration's own VimEnter handlers.
      -- By its path, which announces no ColorScheme.
      vim.schedule(function()
        pcall(dofile, site .. '/colors/tsumugi.lua')
      end)
    end
  end,
})
