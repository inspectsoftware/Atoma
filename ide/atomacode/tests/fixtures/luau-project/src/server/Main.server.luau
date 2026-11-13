local ReplicatedStorage = game:GetService("ReplicatedStorage")
local Util = require(ReplicatedStorage.Shared.Util)
local Util2 = require(game.ReplicatedStorage.Shared.Util)

local n = Util.add(1, 2)
local bad = Util2.add(1, "two")
local s = "😀😀"; local oops: number = s

print(n, bad, oops, Util.greeting)
