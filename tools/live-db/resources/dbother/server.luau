-- Must not see the other resource's tables, and must not hold it up.
db.all("SELECT * FROM owned_vehicles", function(rows, why) print(if rows == nil then "PASS other table hidden: " .. tostring(why) else "FAIL saw the other table") end)
db.run("ATTACH 'dbtest.db' AS x", function(n, why) print(if why then "PASS attach refused: " .. why else "FAIL attached") end)
db.scalar("WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM c) SELECT count(*) FROM c", function(n, why) print(if why then "PASS endless query stopped: " .. why else "FAIL") end)
