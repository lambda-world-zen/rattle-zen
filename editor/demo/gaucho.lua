-- Gaucho in Neovim with the language server the Gaucho-written compiler builds (gaucho/editor/build.sh).
-- GAUCHO_LSP is that program; it is lent only its standard input.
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
