-- Runs before PoB starts. PoB parses its whole unique and rare item database at start (~40% of the start time) for the
-- item browser in its window. Here only the uniques a character wears are ever looked up, so bridge.lua reads those when asked.
setmetatable(_G, { __newindex = function(t, k, v)
	if k == "pairsYield" then -- PoB's iterator for exactly this loading
		local walk = v
		v = function(list)
			if data and (list == data.uniques or list == data.rares) then return function() end end
			return walk(list)
		end
		setmetatable(t, nil)
	end
	rawset(t, k, v)
end })
