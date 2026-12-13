-- Every new VM builds the same fixed circle, including on late join.
local point = {x=10, y=20, z=30}
local depot = Symbols.add(point, "Depot", 0x3399ff, 1, 0.8, 500, 25)
assert(Symbols.read(depot, point).inside)
