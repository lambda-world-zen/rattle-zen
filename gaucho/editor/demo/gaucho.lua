-- Gaucho in Neovim with the language server the Gaucho-written compiler builds (gaucho/editor/build.sh).
-- GAUCHO_LSP is that program; it is lent only its standard input.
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

vim.filetype.add({ extension = { gh = "gaucho" } })
vim.api.nvim_create_autocmd("FileType", {
  pattern = "gaucho",
  callback = function(ev)
    vim.lsp.start({
      name = "gaucho",
      cmd = { os.getenv("GAUCHO_LSP"), "--input" },
      root_dir = vim.fs.dirname(vim.api.nvim_buf_get_name(ev.buf)),
    }, { bufnr = ev.buf })
  end,
})
