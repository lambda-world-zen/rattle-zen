-- Gaucho in Neovim with the language server the Gaucho-written compiler builds (gaucho/editor/build.sh).
-- GAUCHO_LSP is that program. It is lent its standard input, the disk to read, so that an imported file is found
-- wherever the program stands, and an empty folder of its own to write to, which it never uses.
-- The native server answers a code action with an edit for the version of the file it read. A fill offered before a
-- later edit must not land: an edit for another version than the buffer's now is refused, as the LSP rules ask.
local apply = vim.lsp.util.apply_workspace_edit
vim.lsp.util.apply_workspace_edit = function(edit, encoding)
  for _, change in ipairs(edit.documentChanges or {}) do
    local doc = change.textDocument
    if doc and doc.version then
      local b = vim.uri_to_bufnr(doc.uri)
      if vim.b[b].changedtick ~= doc.version then
        error("refused: this fill was offered for version " .. doc.version .. " of the file, which has changed since")
      end
    end
  end
  return apply(edit, encoding)
end

local output = vim.fn.tempname()
vim.fn.mkdir(output, "p", "0o700")

-- gaucho.syntax says which forms of syntax a project may use: open, its changes count at once in the files below it.
vim.filetype.add({ extension = { gh = "gaucho" }, filename = { ["gaucho.syntax"] = "gaucho" } })
vim.api.nvim_create_autocmd("FileType", {
  pattern = "gaucho",
  callback = function(ev)
    vim.lsp.start({
      name = "gaucho",
      cmd = { os.getenv("GAUCHO_LSP"), "/", output, "--input" },
      root_dir = vim.fs.dirname(vim.api.nvim_buf_get_name(ev.buf)),
    }, { bufnr = ev.buf })
  end,
})
