-- Mock only the trusted host surfaces; no real gameplay, transport or crashes.
rx, hooks, calls, lines, time = {}, {}, {}, {}, 12
net={on=function(name,fn) rx[name]=fn end,emit=function(...) table.insert(calls,{...}) end}
on=function(name,fn) hooks[name]=fn end
now=function() return time end
print=function(line) table.insert(lines,line) end
