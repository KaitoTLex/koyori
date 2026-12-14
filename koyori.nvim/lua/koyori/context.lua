local M = {}
local api, fn, uv = vim.api, vim.fn, vim.uv
local denied = {['agents.md']=true,['claude.md']=true,['config.json']=true,['auth.json']=true,kubeconfig=true,env=true}

-- Restrict context, reload and jump to regular, nonsymlink project files.
function M.file(root, path)
  if root=='/' or path:sub(1,#root+1)~=root..'/' then return end
  local rel=path:sub(#root+2)
  if rel:find('[^%w %._/-]') or rel:find('//',1,true) then return end
  for name in rel:lower():gmatch('[^/]+') do
    if name:match('^%.') or name:match('^id_') or denied[name] or name:find('secret') or name:find('credential') or name:find('password') or name:find('token') or name:match('%.pem$') or name:match('%.key$') or name:match('%.p12$') or name:match('%.pfx$') then return end
  end
  local stat=uv.fs_lstat(path)
  if stat and stat.type=='file' and stat.nlink==1 and stat.size<=131072 and uv.fs_realpath(path)==path then return rel,stat end
end

local function buffers(root,visit)
  for _,b in ipairs(api.nvim_list_bufs()) do
    if api.nvim_buf_is_loaded(b) and vim.bo[b].buftype=='' then
      local name,stat=M.file(root,api.nvim_buf_get_name(b))
      if name then visit(b,name,stat) end
    end
  end
end

function M.refresh(t)
  buffers(t.root,function(b,name,s)
    local stamp=table.concat({s.ino,s.size,s.mtime.sec,s.mtime.nsec},':')
    local old=t.stamps[b]
    t.stamps[b]=stamp
    if old and old~=stamp then
      if vim.bo[b].modified then
        vim.b[b].koyori_conflict=true
        api.nvim_echo({{'koyori: dirty buffer '..b,'WarningMsg'}},true,{})
      else
        local before=vim.bo[b].autoread
        vim.bo[b].autoread=true
        pcall(api.nvim_cmd,{cmd='checktime',count=b},{})
        if api.nvim_buf_is_valid(b) then vim.bo[b].autoread=before end
      end
    end
  end)
end

local function region(kind)
  if kind then
    return fn.getregion(fn.getpos("'["),fn.getpos("']"),{type=({char='v',line='V',block='\22'})[kind]})
  end
  local mode=fn.mode()
  if mode=='v' or mode=='V' or mode=='\22' then
    return fn.getregion(fn.getpos('v'),fn.getpos('.'),{type=mode,exclusive=vim.o.selection=='exclusive'})
  end
  return {fn.expand('<cword>')}
end

function M.expand(root,template,kind)
  local buf=api.nvim_get_current_buf()
  local name=M.file(root,api.nvim_buf_get_name(buf))
  assert(name and vim.bo[buf].buftype=='','koyori: expected a safe file in the original project')
  local function lines(a,b) return table.concat(api.nvim_buf_get_lines(buf,a,b,false),'\n') end
  local sources={
    this=function() return table.concat(region(kind),'\n') end,
    buffer=function() return name..'\n'..lines(0,-1) end,
    visible=function() return lines(fn.line('w0')-1,fn.line('w$')) end,
    buffers=function()
      local list={}; buffers(root,function(_,path) table.insert(list,path) end)
      return table.concat(list,'\n')
    end,
    diagnostics=function()
      local list={}
      for _,d in ipairs(vim.diagnostic.get(buf)) do table.insert(list,name..':'..(d.lnum+1)..' '..d.message) end
      return table.concat(list,'\n')
    end,
    marks=function()
      local list={}
      for _,m in ipairs(fn.getmarklist(buf)) do
        if m.mark:match("^'[a-z]$") then table.insert(list,m.mark..' '..name..':'..m.pos[2]) end
      end
      return table.concat(list,'\n')
    end,
    quickfix=function()
      local list={}
      for _,q in ipairs(fn.getqflist()) do
        if q.bufnr==buf then table.insert(list,name..':'..q.lnum..' '..q.text) end
      end
      return table.concat(list,'\n')
    end,
  }
  local text=template:gsub('%.%.%.$',''):gsub('@([%w_]+)',function(key) if sources[key] then return sources[key]() end end)
  assert(#text>0 and #text<=65536,'koyori: empty or oversized context')
  return text
end
return M
