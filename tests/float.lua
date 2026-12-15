vim.o.termguicolors = true
vim.opt.rtp:prepend(vim.env.ROOT..'/koyori.nvim')
local buf = vim.api.nvim_create_buf(false, true)
vim.api.nvim_open_win(buf, true, {relative='editor', row=1, col=1, width=vim.o.columns-2, height=vim.o.lines-5, style='minimal'})
local function change(color)
  vim.api.nvim_set_hl(0, 'AccentFixture', {fg=color})
  vim.api.nvim_set_hl(0, 'Function', {link='AccentFixture'})
  vim.api.nvim_exec_autocmds('ColorScheme', {pattern='fixture'})
end
change('#123456')
vim.fn.jobstart({vim.env.BIN, '--standalone'}, {term=true, on_exit=function() vim.schedule(function() vim.cmd('qa!') end) end})
vim.cmd('startinsert')
vim.keymap.set('t', '<F5>', function() change('#654321') end)
vim.keymap.set('t', '<F6>', function()
  local p = {}
  for i=0,15 do p[('base%02X'):format(i)] = ('%02x7799'):format(i) end
  require('koyori').setup({base16=p})
  change('#987654')
end)
require('koyori').setup({bin=vim.env.BIN})
require('koyori').attach('test')
