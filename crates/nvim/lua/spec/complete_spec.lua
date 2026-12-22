local complete = require("tsumugi.complete")
local server = require("tsumugi.server")

describe("Neovim's own completion", function()
  complete.setup()

  it("is suggested, showing what matches without putting it in the text", function()
    eq("menuone,noinsert", vim.o.completeopt)
    eq(true, complete.on())
  end)

  it("shows and puts an offer as it was made, however Neovim would", function()
    local offered = {
      start = 1,
      items = { { word = "$deploy ", abbr = "$deploy", menu = "Deploy the service", info = "[ops]" } },
    }
    local item = server.items(offered, "/deploy", { line = 0, character = 7 }).items[1]
    eq({
      word = "$deploy ",
      abbr = "$deploy",
      kind = "",
      menu = "Deploy the service",
      info = "[ops]",
    }, complete.shown(item))
    item.documentation = nil
    eq("", complete.shown(item).info)
  end)

  it("shows the language server's offers once it attaches", function()
    local buf = vim.api.nvim_create_buf(false, true)
    vim.api.nvim_set_current_buf(buf)
    server.start(buf, function()
      return nil
    end)
    wait(function()
      return #vim.api.nvim_get_autocmds({ event = "TextChangedI", buffer = buf }) > 0
    end, "enabled")
  end)

  it("lets go of what it asked once the text moves on to where nothing is offered", function()
    -- One already running would be taken for the one started here.
    for _, running in ipairs(vim.lsp.get_clients({ name = server.NAME })) do
      running:stop()
    end
    wait(function()
      return #vim.lsp.get_clients({ name = server.NAME }) == 0
    end, "stopped")
    local buf = vim.api.nvim_create_buf(false, true)
    vim.api.nvim_set_current_buf(buf)
    local answer
    local id = server.start(buf, function(_, done)
      answer = done
      return nil, true
    end)
    wait(function()
      return #vim.api.nvim_get_autocmds({ event = "TextChangedP", buffer = buf }) > 0
    end, "enabled")
    local answered = false
    vim.lsp.get_client_by_id(id):request("textDocument/completion", {
      textDocument = { uri = vim.uri_from_bufnr(buf) },
      position = { line = 0, character = 0 },
    }, function()
      answered = true
    end, buf)
    wait(function()
      return answer ~= nil
    end, "asked")
    vim.api.nvim_buf_set_lines(buf, 0, -1, false, { "picked " })
    vim.api.nvim_exec_autocmds("TextChangedP", { buffer = buf })
    answer(nil)
    eq(false, answered)
    eq({}, vim.lsp.get_client_by_id(id).requests)
  end)

  it("is left to a configuration's own plugin once it turns it off", function()
    vim.g.tsumugi_autocomplete = false
    eq(false, complete.on())
    local buf = vim.api.nvim_create_buf(false, true)
    vim.api.nvim_set_current_buf(buf)
    server.start(buf, function()
      return nil
    end)
    local attached = vim.wait(500, function()
      return #vim.lsp.get_clients({ name = server.NAME, bufnr = buf }) > 0
    end, 10)
    eq(true, attached)
    eq(0, #vim.api.nvim_get_autocmds({ event = "TextChangedI", buffer = buf }))
    vim.g.tsumugi_autocomplete = true
  end)
end)
