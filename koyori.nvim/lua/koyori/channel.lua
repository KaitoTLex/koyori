-- Never put editor tokens or drafts on argv, a shell, or a terminal.
local uv=vim.uv
local serial=0
return function(t,op,callback)
  serial=serial+1
  local id=tostring(serial)
  local payload=vim.json.encode({v=1,id=id,action='editor',args={instance=t.instance,editor=t.token,bridge=op}})..'\n'
  local pipe=uv.new_pipe(false)
  local timer=uv.new_timer()
  local bytes=''
  local function finish(value,err)
    if pipe:is_closing() then return end
    pipe:close(); timer:close()
    vim.schedule(function()
      if not t.closed then callback(value,err or 'disconnected') end
    end)
  end
  timer:start(1500,0,function() finish() end)
  pipe:connect(t.socket,function(err)
    if pipe:is_closing() then return end
    if err then return finish() end
    pipe:write(payload)
    pipe:read_start(function(problem,data)
      if problem or not data or #bytes+#data>1048576 then return finish() end
      bytes=bytes..data
      if not bytes:find('\n',1,true) then return end
      local ok,r=pcall(vim.json.decode,bytes)
      if not ok or type(r)~='table' or r.id~=id or r.v~=1 then return finish() end
      if r.ok then finish(r.result) else finish(nil,r.error and r.error.code) end
    end)
  end)
end
