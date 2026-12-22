-- What is offered after `@`, `/` or `$` is shown as it is typed by Neovim's
-- own completion, without putting it in the text until it is chosen. A
-- configuration that completes with a plugin of its own sets
-- `g:tsumugi_autocomplete` to false, and the plugin finds the offers as the
-- completion of the language server named tsumugi.
local offer = require("tsumugi.offer")
local server = require("tsumugi.server")

local M = {}

--- Whether Neovim's own completion shows what tsumugi offers.
function M.on()
  return vim.g.tsumugi_autocomplete ~= false
end

--- What the menu shows and puts for `item`, an item of the language server's.
--- Neovim's own reading of an item differs from version to version: 0.14 puts
--- what was typed in place of a word that does not begin with it, and shows
--- the detail in the documentation rather than the menu.
function M.shown(item)
  return {
    word = item.textEdit.newText,
    abbr = item.label,
    kind = "",
    menu = item.detail,
    info = item.documentation or "",
  }
end

--- Take back what `client` was asked to complete in `buf` and has not
--- answered.
local function take_back(client, buf)
  for id, request in pairs(vim.deepcopy(client.requests)) do
    if request.type == "pending" and request.bufnr == buf and request.method == "textDocument/completion" then
      client:cancel_request(id)
    end
  end
end

--- Show what the language server `client` offers in `buf` with Neovim's own
--- completion.
function M.enable(client, buf)
  vim.lsp.completion.enable(true, client.id, buf, {
    convert = M.shown,
  })
  -- Asked on every change of a word that starts with one of them, not only
  -- as they are typed: Neovim's own trigger gives up on a character typed
  -- right after them, and nothing would offer again once nothing matched or
  -- a directory was chosen.
  vim.api.nvim_create_autocmd({ "TextChangedI", "TextChangedP" }, {
    buffer = buf,
    callback = function()
      if M.on() and offer.offers(vim.api.nvim_get_current_line():sub(1, vim.fn.col(".") - 1)) then
        vim.lsp.completion.get()
      else
        -- An answer to what was typed before, such as the start of a word
        -- just picked from the menu, would show the menu anew.
        take_back(client, buf)
      end
    end,
  })
end

--- Show tsumugi's offers with Neovim's own completion once its language
--- server attaches, unless the configuration has turned that off by then.
function M.setup()
  vim.o.completeopt = "menuone,noinsert"
  vim.g.tsumugi_autocomplete = true
  vim.api.nvim_create_autocmd("LspAttach", {
    callback = function(ev)
      local client = vim.lsp.get_client_by_id(ev.data.client_id)
      if client and client.name == server.NAME and M.on() then
        M.enable(client, ev.buf)
      end
    end,
  })
end

return M
