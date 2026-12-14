# Server resource database

No extra service. A started resource with a lowercase ASCII name (letters, numbers, _ or -) gets data/db/name.db beside the configuration on its first call. Keep the data directory private on a local disk, with no links. Stop the server before opening a live file elsewhere. DELETE journal and synchronous EXTRA avoid a persistent WAL; keep journal and file together after interruptions. An error never triggers automatic file deletion. Stop and investigate before retrying an uncertain commit.

Optional server.toml defaults:
```toml
[database]
enabled=true
rows=1000
bytes=1048576
sql=16384
values=250
statements=64
run_ms=2000
wait_ms=5000
open=64
file_bytes=1073741824
[database.groups]
# economy=["bank","shops"]  # shared group.economy.db; no data migrated
```
Use callbacks after startup, not during initial module load. All calls receive (result,error); nil on error, db.NULL for SQL NULL. Large signed integers over the exact Luau range come back as decimal strings; bind decimal strings to INTEGER columns. No blobs. Choose distinct column names. db.one and db.scalar expect at most one row. db.insert is for plain rowid inserts only.
```lua
db.run("CREATE TABLE IF NOT EXISTS wallets(id TEXT PRIMARY KEY, cash INTEGER)", function(_,err) print(err) end)
db.run("INSERT INTO wallets VALUES(?,?) ON CONFLICT(id) DO UPDATE SET cash=excluded.cash", {"demo",30}, print)
db.scalar("SELECT SUM(cash) FROM wallets", print)
db.all("SELECT plate FROM garage WHERE owner=@p", {p="demo"}, print)
db.insert("INSERT INTO shop_log(body) VALUES(?)", {"sale"}, print)
```
Create garage and shop_log tables before the last two examples. Bind player input rather than constructing SQL. The script is responsible for checking player identity and zone again at callback time. No bank ledger or KVP changes.

Transactions accept a dense array of SQL strings or {query=...,values={...}} tables, and call back with true or false and an optional error. A failed statement rolls the whole list back when the private connection closes. No manually supplied transaction control.
Use db.thread(function() local v,e=db.scalar.await("SELECT 1"); print(v,e) end) in native server resources, or use CreateThread with FiveM scripts. Await resumes with the remaining budget. Recheck the original player before sending responses.

FiveM: MySQL.ready schedules a server thread. MySQL.query.await("SELECT * FROM garage WHERE owner=?", {id}) returns rows. MySQL.Async.fetchAll(sql,args,callback) and exports.oxmysql:query(sql,args,callback) use the same resource file. Optional MySQL.lua library lines require no install. Raw selects return rows. Prepare unwraps a single row and then its single column. Multiple parameter sets are sequential, not atomic; use transaction for all-or-nothing. Database time is not CPU time, and the script keeps its remaining budget on resume.
