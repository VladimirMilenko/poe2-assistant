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

-- PoB reads a line of item text by trying every phrase it knows (about ten thousand patterns, several times over), and a plan tries
-- hundreds of new items. Here only the phrases are tried whose fixed text is in the line: each is filed under four letters every
-- line it matches must have. The order stays the same, so what is found is the same. PoB's file isn't changed: `loadfile` hands out
-- its text with the two loops going through `likely` instead of `pairs`, or as it is when it doesn't look as expected.
local PIECE = 4

-- The longest text without gaps that is in everything a Lua pattern matches.
local function fixedText(pattern)
	local best, run, i = "", "", 1
	local function cut()
		if #run > #best then best = run end
		run = ""
	end
	while i <= #pattern do
		local c = pattern:sub(i, i)
		local text -- the letter this piece stands for, if it's always the same
		if c == "(" or c == ")" or c == "^" and i == 1 or c == "$" and i == #pattern then
			i = i + 1
			text = ""
		elseif c == "%" then
			local n = pattern:sub(i + 1, i + 1)
			if n == "b" then
				i = i + 4
			elseif n == "f" then
				i = i + 2 -- the set after it is cut off as one
			else
				i = i + 2
				if n:match("%p") then text = n end
			end
		elseif c == "[" then
			i = i + 1
			if pattern:sub(i, i) == "^" then i = i + 1 end
			repeat -- a "]" that comes first belongs to the set
				i = i + (pattern:sub(i, i) == "%" and 2 or 1)
			until i > #pattern or pattern:sub(i, i) == "]"
			i = i + 1
		else
			i = i + 1
			if c ~= "." then text = c end
		end
		if text ~= "" then
			if pattern:sub(i, i):match("[%*%+%-%?]") then
				i = i + 1
				text = nil
			end
			if text then run = run .. text else cut() end
		end
	end
	cut()
	return best
end

local filed = setmetatable({}, { __mode = "k" })
local function file(list, plain)
	local phrases, texts, common = {}, {}, {}
	for phrase, what in pairs(list) do
		local n = #phrases + 1
		phrases[n] = { phrase, what }
		texts[n] = plain and phrase or fixedText(phrase)
		for i = 1, #texts[n] - PIECE + 1 do
			local p = texts[n]:sub(i, i + PIECE - 1)
			common[p] = (common[p] or 0) + 1
		end
	end
	local f = { phrases = phrases, always = {}, by = {}, asked = {}, round = 0 }
	for n, text in ipairs(texts) do
		local rarest
		for i = 1, #text - PIECE + 1 do
			local p = text:sub(i, i + PIECE - 1)
			if not rarest or common[p] < common[rarest] then rarest = p end
		end
		local to = f.always
		if rarest then
			f.by[rarest] = f.by[rarest] or {}
			to = f.by[rarest]
		end
		to[#to + 1] = n
	end
	return f
end

-- Like pairs(list), without most of the phrases that can't be in `line` (in small letters).
local function likely(list, line, plain)
	local kinds = filed[list]
	if not kinds then
		kinds = {}
		filed[list] = kinds
	end
	local kind = plain and "plain" or "pattern"
	local f = kinds[kind]
	if not f then
		f = file(list, plain)
		kinds[kind] = f
	end
	local found, n = {}, #f.always
	for i = 1, n do found[i] = f.always[i] end
	f.round = f.round + 1
	for i = 1, #line - PIECE + 1 do
		local here = f.by[line:sub(i, i + PIECE - 1)]
		if here and f.asked[here] ~= f.round then
			f.asked[here] = f.round
			for k = 1, #here do
				n = n + 1
				found[n] = here[k]
			end
		end
	end
	table.sort(found)
	local i = 0
	return function()
		i = i + 1
		local p = f.phrases[found[i]]
		if p then return p[1], p[2] end
	end
end

local open = loadfile
function loadfile(name, ...)
	if name ~= "Modules/ModParser.lua" then return open(name, ...) end
	local f = io.open(name, "rb")
	local text = f and f:read("*a")
	if f then f:close() end
	if not text then return open(name, ...) end
	local a, b
	text, a = text:gsub("in pairs%(patternList%) do", "in PIECES(patternList, lineLower, plain) do")
	text, b = text:gsub("in pairs%(jewelFuncList%) do(%s+local _, _, cap1)", "in PIECES(jewelFuncList, lineLower) do%1")
	if a ~= 1 or b ~= 1 then return open(name, ...) end
	return loadstring("local PIECES = ...; return function(...) " .. text .. "\nend", "@" .. name)(likely)
end
