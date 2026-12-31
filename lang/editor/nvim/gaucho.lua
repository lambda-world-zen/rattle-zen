-- Gaucho in Neovim: .gh files are Gaucho, checked by gaucho lsp as you type.
-- GAUCHO selects the gaucho command for both the server and the runner.
-- Keys: <space>f fills the hole under the cursor (code actions), <space>r runs the file, ]d next problem.
vim.filetype.add({ extension = { gh = "gaucho" } })
vim.g.mapleader = " "

local function start(buf)
  vim.lsp.start({
    name = "gaucho",
    cmd = { os.getenv("GAUCHO") or "gaucho", "lsp" },
    -- One server for all files of a project, so a module sees its neighbours before they are saved.
    root_dir = vim.fs.root(buf, { "gaucho.toml", ".git" }) or vim.fs.dirname(vim.api.nvim_buf_get_name(buf)),
  }, { bufnr = buf })
end

vim.api.nvim_create_autocmd("FileType", {
  pattern = "gaucho",
  callback = function(ev)
    start(ev.buf)
    vim.keymap.set("n", "<leader>f", vim.lsp.buf.code_action, { buffer = ev.buf, desc = "fill the hole" })
    vim.keymap.set("n", "<leader>r", function()
      vim.cmd.write()
      vim.cmd("!" .. (os.getenv("GAUCHO") or "gaucho") .. " run %")
    end, { buffer = ev.buf, desc = "run this file" })
  end,
})
