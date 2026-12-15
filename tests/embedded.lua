vim.g.mapleader=' '
vim.o.timeoutlen=1800
vim.o.termguicolors=true
vim.opt.rtp:prepend(vim.env.PLUGIN or vim.env.ROOT..'/koyori.nvim')
if vim.env.TOGGLE then
  vim.opt.rtp:prepend(vim.env.TOGGLE)
  require('toggleterm').setup({shade_terminals=false, float_opts={border='single',width=function() return vim.o.columns-2 end,height=35}})
end
vim.keymap.set('t','<C-Esc>',[[<C-\><C-n>]])
-- A common terminal mapping; koyori's buffer shadows it so Esc reaches the prompt.
vim.keymap.set('t','<Esc>',[[<C-\><C-n>]])
vim.keymap.set({'n','t','v'},'<C-l>',function() vim.g.parent_key=true end)
vim.keymap.set('n','+','<C-a>')
vim.keymap.set('n','-','<C-x>')
vim.cmd('edit sample.txt')
local src=vim.api.nvim_get_current_buf()
vim.cmd('badd dirty.txt')
local dirty=vim.fn.bufnr('dirty.txt')
vim.fn.bufload(dirty)
vim.api.nvim_buf_set_lines(dirty,0,-1,false,{'unsaved'})
vim.diagnostic.set(vim.api.nvim_create_namespace('test'),src,{{lnum=0,col=0,message='fixture diagnosis'}})
vim.fn.setqflist({{bufnr=src,lnum=2,text='fixture item'}})
vim.cmd('normal! ma')
local k=require('koyori')
k.setup({bin=vim.env.BIN,mappings=true,toggleterm=vim.env.TOGGLE~=nil})
vim.keymap.set('n','<F6>',function() k.ask('@buffer @buffers @marks @quickfix @visible @diagnostics') end)
vim.keymap.set('t','<F5>',function()
  vim.api.nvim_set_hl(0,'Function',{fg='#654321'})
  vim.api.nvim_exec_autocmds('ColorScheme',{pattern='fixture'})
end)
local function report()
  local b=vim.api.nvim_get_current_buf()
  local t=vim.env.TOGGLE and require('toggleterm.terminal').get(101,true)
  vim.fn.writefile({vim.json.encode({name=vim.fn.expand('%:t'),line=vim.fn.line('.'),mode=vim.fn.mode(1),
    conflict=vim.b[dirty].koyori_conflict==true,parent=vim.g.parent_key==true,toggle=t and t.bufnr==b or false,
    first=vim.api.nvim_buf_get_lines(src,0,1,false)[1],dirty=vim.api.nvim_buf_get_lines(dirty,0,1,false)[1],
    cwd=vim.fn.getcwd(),prompt=vim.b.koyori_prompt==true,space=vim.fn.mapcheck(' ','t')})},vim.env.HOME..'/report')
  vim.defer_fn(report,40)
end
report()
