-- The way a ported FiveM script looks: table first, then MySQL.ready.
MySQL.query([[CREATE TABLE IF NOT EXISTS `owned_vehicles` (
  `id` INT(11) NOT NULL AUTO_INCREMENT,
  `owner` VARCHAR(60) NOT NULL,
  `plate` VARCHAR(12) NOT NULL,
  `vehicle` LONGTEXT NULL DEFAULT NULL,
  `stored` TINYINT(1) NOT NULL DEFAULT 0,
  `bought` TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
  PRIMARY KEY (`id`) USING BTREE,
  UNIQUE KEY `plate` (`plate`),
  KEY `owner` (`owner`(20)) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=10 DEFAULT CHARSET=utf8mb4 COLLATE='utf8mb4_general_ci']])
MySQL.query('CREATE TABLE IF NOT EXISTS runs (name VARCHAR(20) PRIMARY KEY, n INT NOT NULL)')
local bad = 0
local function check(what, ok, got) if not ok then bad = bad + 1 end print(('%s %s %s'):format(ok and 'PASS' or 'FAIL', what, ok and '' or tostring(got))) end
MySQL.ready(function()
  local stopped = MySQL.scalar.await('SELECT n FROM runs WHERE name = ?', { 'stopping' })
  local loop = MySQL.scalar.await('SELECT n FROM runs WHERE name = ?', { 'confirmed' })
  print('FOUND stopping=' .. tostring(stopped) .. ' confirmed=' .. tostring(loop))
  MySQL.query.await('DELETE FROM owned_vehicles')
  local text = [[Jörg's "car"; -- no 🚗 ENGINE=InnoDB]]
  local id = MySQL.insert.await('INSERT INTO owned_vehicles (owner, plate, vehicle) VALUES (?, ?, ?)', { 'a', 'SIXM 1', text })
  check('new id from 10 on', id and id >= 10, id)
  local row = MySQL.single.await('SELECT * FROM owned_vehicles WHERE plate = ?', { 'sixm 1' })
  check('text unchanged', row and row.vehicle == text, row and row.vehicle)
  check('yes/no field is false', row and row.stored == false, row and row.stored)
  check('date is a number', row and type(row.bought) == 'number' and row.bought > 1.7e12, row and row.bought)
  check('rows changed', MySQL.update.await('UPDATE owned_vehicles SET stored = ? WHERE plate = ? LIMIT 1', { true, 'SIXM 1' }) == 1)
  check('yes/no field is true', MySQL.scalar.await('SELECT stored FROM owned_vehicles WHERE id = ?', { id }) == true)
  check('broken transaction says false', MySQL.transaction.await({ { query = 'UPDATE owned_vehicles SET owner = ?', values = { 'x' } }, { query = 'INSERT INTO nothing VALUES (1)' } }) == false)
  check('and changed nothing', MySQL.scalar.await('SELECT owner FROM owned_vehicles WHERE id = ?', { id }) == 'a')
  local started, ticks = GetGameTimer(), 0
  local counting = true
  CreateThread(function() while counting do ticks = ticks + 1 Wait(0) end end)
  for i = 1, 200 do MySQL.insert.await('INSERT INTO owned_vehicles (owner, plate) VALUES (?, ?)', { 'b', 'P' .. i }) end
  local took = GetGameTimer() - started
  counting = false
  print(('TIME 200 saves one after another: %d ms, server ticks meanwhile: %d'):format(took, ticks))
  local s2 = GetGameTimer()
  local many = {}
  for i = 1, 60 do many[i] = { query = 'UPDATE owned_vehicles SET stored = 1 WHERE plate = ?', values = { 'P' .. i } } end
  check('60 in one transaction', MySQL.transaction.await(many) == true)
  print(('TIME 60 in one transaction: %d ms'):format(GetGameTimer() - s2))
  exports.oxmysql:query('SELECT COUNT(*) AS n FROM owned_vehicles', {}, function(r)
    check('export and count', r and r[1].n == 201, r and r[1] and r[1].n)
    print('RESULT ' .. (bad == 0 and 'all passed' or bad .. ' failed'))
    -- From here on count up, until the server is killed.
    CreateThread(function() local i = (loop or 0) while true do i = i + 1
      MySQL.query.await('INSERT INTO runs (name, n) VALUES (?, ?) ON DUPLICATE KEY UPDATE n = VALUES(n)', { 'confirmed', i })
      if i % 50 == 0 then print('CONFIRMED ' .. i) end end end)
  end)
end)
AddEventHandler('onResourceStop', function()
  MySQL.query('INSERT INTO runs (name, n) VALUES (?, 1) ON DUPLICATE KEY UPDATE n = n + 1', { 'stopping' })
end)
