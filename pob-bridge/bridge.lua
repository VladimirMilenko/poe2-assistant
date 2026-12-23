-- Glue between the gear helper and Path of Building (PoE2), loaded after PoB's HeadlessWrapper.lua.
-- Uses only PoB's public-ish internals (the same calls its own UI makes); PoB files are not modified.
local dkjson = require("dkjson")

Bridge = {}

local MAIN_SLOTS = { "Weapon 1", "Weapon 2", "Helmet", "Body Armour", "Gloves", "Boots", "Amulet", "Ring 1", "Ring 2", "Belt" }
local MAIN = {}
for _, s in ipairs(MAIN_SLOTS) do MAIN[s] = true end

-- Output fields we report (PoB names). Missing / non-finite values are dropped.
local OUT_KEYS = {
	"Life", "LifeUnreserved", "EnergyShield", "Mana", "ManaUnreserved", "Spirit", "SpiritUnreserved", "Ward",
	"Str", "Dex", "Int", "ReqStr", "ReqDex", "ReqInt",
	"FireResist", "ColdResist", "LightningResist", "ChaosResist",
	"FireResistOverCap", "ColdResistOverCap", "LightningResistOverCap", "ChaosResistOverCap",
	"Armour", "Evasion", "BlockChance", "SpellBlockChance", "TotalEHP", "PhysicalMaximumHitTaken", "FireMaximumHitTaken",
	"ColdMaximumHitTaken", "LightningMaximumHitTaken", "ChaosMaximumHitTaken",
	"LifeRegenRecovery", "ManaRegenRecovery", "EffectiveMovementSpeedMod", "MovementSpeedMod",
	"TotalDPS", "CombinedDPS", "FullDPS", "TotalDot", "AverageHit", "AverageDamage", "Speed", "CritChance", "CritMultiplier", "HitChance", "ManaCost", "LifeCost",
}

local function finite(v) return type(v) == "number" and v == v and v ~= math.huge and v ~= -math.huge end
local function pick(out)
	local t = {}
	if not out then return t end
	for _, k in ipairs(OUT_KEYS) do if finite(out[k]) then t[k] = out[k] end end
	-- a limit under 75% (some keystones and uniques): no resistance gets past it, so nobody should ask for more
	for _, e in ipairs({ "Fire", "Cold", "Lightning" }) do
		local limit = (out[e .. "Resist"] or 75) + (out["Missing" .. e .. "Resist"] or 0)
		if limit < 75 then t[e .. "ResistLimit"] = limit end
	end
	Army.apply(t, out) -- a minion skill: PoB keeps what one minion does apart
	return t
end

-- ───────── speed ─────────
-- PoB recalculates everything its window could show: a cost check of every other skill (~85% of the time), a second pass
-- for the breakdown page, a calculator for tooltips. The numbers this file reports come from the first pass alone, so the
-- rest is left out here. Nothing in PoB's files changes; Bridge.selfCheck compares against PoB's untouched calculation.
local plain = false -- true: PoB's own code runs untouched (selfCheck)

-- PoB compiles its calculation modules again for every new build. Same file, same code: keep the compiled chunk, which
-- also keeps LuaJIT's machine code for it.
local loadModule, chunks = LoadModule, {}
local hookCalcs
function LoadModule(name, ...)
	if not name:match("^Modules/") then return loadModule(name, ...) end
	local f = chunks[name]
	if not f then
		local err
		f, err = loadfile(name:match("%.lua") and name or name .. ".lua")
		if not f then error("LoadModule() error loading '" .. name .. "': " .. err) end
		chunks[name] = f
	end
	if name == "Modules/Calcs" then return hookCalcs(f(...)) end
	return f(...)
end

local function anyFullDPS()
	for _, g in ipairs(build.skillsTab.socketGroupList) do if g.includeInFullDPS then return true end end
	return false
end

local hooked = setmetatable({}, { __mode = "k" })
local pobMisc -- PoB's getMiscCalculator, unhooked
function hookCalcs(calcs)
	if hooked[calcs.buildOutput] then return calcs end
	local buildOutput, buildActiveSkill, calcFullDPS = calcs.buildOutput, calcs.buildActiveSkill, calcs.calcFullDPS
	local perform, skillCount = calcs.perform, calcs.getActiveSkillCount
	pobMisc = calcs.getMiscCalculator
	local costPass = false
	function calcs.buildOutput(b, mode)
		if plain or b ~= build then return buildOutput(b, mode) end
		if mode == "CALCS" then return b.calcsTab.mainEnv end -- breakdown page
		costPass = mode == "MAIN"
		local ok, env = pcall(buildOutput, b, mode)
		costPass = false
		if not ok then error(env, 0) end
		return env
	end
	hooked[calcs.buildOutput] = true
	-- calls without `limited` come from the cost check of every skill; triggers pass it and are needed
	function calcs.buildActiveSkill(env, mode, skill, uuid, limited)
		if costPass and mode == "MAIN" and limited == nil then return end
		return buildActiveSkill(env, mode, skill, uuid, limited)
	end
	function calcs.calcFullDPS(b, mode, override, specEnv)
		if b ~= build then return calcFullDPS(b, mode, override, specEnv) end
		local function sum() return calcFullDPS(b, mode, override, specEnv) end
		return Army.full(calcs, anyFullDPS(), sum, mode, override, specEnv or {}) or plain and sum() or { combinedDPS = 0, TotalDotDPS = 0, skills = {} } -- no skill is marked for it: always zero
	end
	if not hooked[perform] then
		function calcs.perform(env, skipEHP)
			if not plain and env.build == build then env.buildBreakdown = false end
			perform(env, skipEHP)
			if env.build == build then Army.count(env) end
		end
		function calcs.getActiveSkillCount(skill)
			local n, enabled = skillCount(skill)
			return Army.times(skill) or n, enabled
		end
		hooked[calcs.perform] = true
	end
	-- the hypothetical calculator is made when something asks for it (miscCalc)
	function calcs.getMiscCalculator(b)
		if plain or b ~= build then return pobMisc(b) end
	end
	return calcs
end
hookCalcs(build.calcsTab.calcs)

-- PoB saves every build it closes to a temporary file when it runs from its source folder.
main.disableDevAutoSave = true

-- PoB shows an error in its window and carries on with the previous build; here the call has to fail instead.
local function orFail(open)
	return function(...)
		launch.promptMsg = nil
		open(...)
		local msg = launch.promptMsg
		launch.promptMsg = nil
		if msg then error("Path of Building could not open this build: " .. (msg:gsub("%^x%x%x%x%x%x%x", ""):gsub("%^%d", ""):match("Error:%s*([^\n]+)") or msg), 0) end
	end
end
newBuild, loadBuildFromXML = orFail(newBuild), orFail(loadBuildFromXML)

-- The unique item database, read name by name when PoB looks one up (boot.lua skips loading all of it at start).
if main.uniqueDB and not next(main.uniqueDB.list) then
	local byTitle
	setmetatable(main.uniqueDB.list, { __index = function(list, name)
		if type(name) ~= "string" then return nil end
		if not byTitle then
			byTitle = {}
			for _, group in pairs(data.uniques) do
				for _, raw in pairs(group) do
					local title = raw:match("^%s*([^\r\n]+)")
					if title then
						byTitle[title] = byTitle[title] or {}
						table.insert(byTitle[title], raw)
					end
				end
			end
		end
		local from = 1
		while true do
			local cut = name:find(", ", from, true)
			if not cut then return nil end
			local raws = byTitle[name:sub(1, cut - 1)]
			if raws then
				byTitle[name:sub(1, cut - 1)] = nil -- once; also stops the item from looking itself up
				for _, raw in ipairs(raws) do
					local item = new("Item"):Item(raw, "UNIQUE", true)
					if item.base then
						itemLib.addRuneforgingBaseVariants(item)
						rawset(list, item.name, item)
					end
				end
				return rawget(list, name)
			end
			from = cut + 1
		end
	end })
end

-- Undo history and gem edit boxes belong to PoB's window; both cost time on every pasted skill group.
local quietTab
local gemByName = {}
local function quietUI()
	local st = build.skillsTab
	if quietTab == st then return end
	quietTab = st
	local function nothing() end
	st.AddUndoState, build.itemsTab.AddUndoState, build.configTab.AddUndoState = nothing, nothing, nothing
	function st:SetDisplayGroup(group)
		self.displayGroup = group
		if group then self:ProcessSocketGroup(group) end
	end
	local find = st.FindSkillGem
	function st:FindSkillGem(name) -- tries five patterns on every gem in the game
		local hit = gemByName[name]
		if hit then return nil, hit end
		local err, gem = find(self, name)
		gemByName[name] = gem
		return err, gem
	end
end

-- PoB's calculator for hypotheticals on the current character: calcFunc(override) → stats, and the stats as they are.
-- Call it before changing anything temporarily: it is built from the state at that moment.
local function miscCalc()
	local ct = build.calcsTab
	if not ct.miscCalculator[1] then ct.miscCalculator = { pobMisc(build) } end
	return ct.miscCalculator[1], ct.miscCalculator[2]
end

-- true: a temporary change left its marks on the skill groups (PoB notes there what each gem does). Bridge.call brings them up to date for whoever needs
-- them, so a row of measurements pays for that once.
local stale = false

-- Everything PoB derives from the build (mainEnv, mainOutput, skills granted by items and passives, …), brought up to date.
local function recalc()
	wipeGlobalCache()
	build.outputRevision = build.outputRevision + 1
	build.buildFlag = false
	Army.fresh()
	build.calcsTab:BuildOutput()
	if Army.choose(function() build.calcsTab:BuildOutput() end) then
		build.calcsTab:BuildOutput()
	end
	build.configTab.calcFunc, build.configTab.calcBase = nil, nil
	stale = false
end

-- Just the numbers, for the build as it is now (same calculation as recalc). mainEnv / mainOutput stay as they were.
local function quick()
	local ct = build.calcsTab
	local prevEnv, prevOut = ct.mainEnv, ct.mainOutput
	local ok, out = pcall(function()
		wipeGlobalCache()
		build.outputRevision = build.outputRevision + 1
		local env, playerDB, enemyDB, minionDB = ct.calcs.initEnv(build, "MAIN")
		ct.calcs.perform(env)
		local full = ct.calcs.calcFullDPS(build, "CALCULATOR", {}, { cachedPlayerDB = playerDB, cachedEnemyDB = enemyDB, cachedMinionDB = minionDB })
		local o = env.player.output
		o.SkillDPS, o.FullDPS, o.FullDotDPS = full.skills, full.combinedDPS, full.TotalDotDPS
		ct.mainEnv, ct.mainOutput = env, o
		local charms = build.itemsTab:ReconcileCharmSlots(o.CharmLimit)
		if build.skillsTab:ReconcileSocketGroupWeaponSets(env) or charms then return nil end
		return pick(o)
	end)
	if not ok or not out then -- a skill had to change weapon sets, or this PoB version works differently: the long way
		recalc()
		out = pick(ct.mainOutput)
	end
	ct.mainEnv, ct.mainOutput = prevEnv, prevOut
	stale = true
	return out
end

local ATTRS = { "Str", "Dex", "Int" }
-- An item's own attributes don't help to put it on, but PoB counts them. If the rest of the character has too little for the item
-- put into `slotName`, its stats `t` say so: Needs<attribute> and Without<attribute> (what there is without the item).
local function checkWearable(t, out, slotName, item)
	local modDB = build.calcsTab.mainEnv.modDB
	for _, attr in ipairs(ATTRS) do
		local need = out[attr .. "RequirementsOn" .. slotName] or 0
		if need > 0 and (out["Req" .. attr] or 0) > 0 then -- (0: something lets the character ignore requirements)
			local own = 0
			for _, m in ipairs(item.modList or item.slotModList and item.slotModList[1] or {}) do
				if m.name == attr and m.type == "BASE" and type(m.value) == "number" then own = own + m.value end
			end
			local have = (out[attr] or 0) - math.floor(own * (1 + modDB:Sum("INC", nil, attr) / 100) + 0.5)
			if need - have > (t["Needs" .. attr] or 0) - (t["Without" .. attr] or 0) then
				t["Needs" .. attr], t["Without" .. attr] = need, have
			end
		end
	end
	return t
end

-- PoB says "Focus" for a focus, which isn't a slot.
local function primarySlot(item)
	local slotName = item:GetPrimarySlot()
	return slotName == "Focus" and "Weapon 2" or slotName
end

local function itemSummary(item)
	if not item then return nil end
	local lines = {}
	for _, l in ipairs(item.implicitModLines or {}) do lines[#lines + 1] = { text = l.line, kind = "implicit" } end
	for _, l in ipairs(item.runeModLines or {}) do lines[#lines + 1] = { text = l.line, kind = "rune" } end
	for _, l in ipairs(item.explicitModLines or {}) do lines[#lines + 1] = { text = l.line, kind = "explicit" } end
	local req = item.requirements or {}
	return {
		name = item.name, title = item.title, baseName = item.baseName, type = item.type, rarity = item.rarity,
		primarySlot = item.GetPrimarySlot and primarySlot(item) or nil,
		req = { level = req.level or 0, str = req.strMod or req.str or 0, dex = req.dexMod or req.dex or 0, int = req.intMod or req.int or 0 },
		lines = lines,
	}
end

local function newItem(raw)
	local item = new("Item"):Item((raw:gsub("\r", "")))
	if not item.base then return nil, "Path of Building could not recognise this item's base type." end
	return item
end

-- Items that are only tried on, never put into the build: reading one takes as long as calculating with it, and the same
-- ones are tried again and again. `use` keeps apart copies that may be worn at the same time (one per slot).
-- When it's full, only what wasn't used since the last time goes.
local TRIED_MAX = 800
local triedOn, triedBefore, triedCount = {}, {}, 0
local function tryItem(raw, use, make)
	local key = (use or "") .. "\0" .. raw
	local hit = triedOn[key]
	if hit then return hit end
	local item, err = triedBefore[key], nil
	if not item then item, err = (make or newItem)(raw) end
	if not item then return nil, err end
	if triedCount >= TRIED_MAX then triedOn, triedBefore, triedCount = {}, triedOn, 0 end
	triedOn[key], triedCount = item, triedCount + 1
	return item
end

-- ───────── skills that come with an item ─────────
-- PoB only tidies its skill groups in a full calculation. For an item that is just tried on: the skills of the old one in the slot go,
-- one both have gets the new one's level, and minions that cost no spirit come along. A buff that comes with a new item is left out:
-- you turn it on yourself, if you have the spirit. `on`: it was worn like that before, so its buffs were on too.

-- What PoB would call the number of minions that come for nothing with a skill (as in CalcSetup). nil: none do.
local function freeMinions(s)
	local e = data.skills[s.skillId]
	if not e or not e.skillTypes[SkillType.MultipleReservation] then return nil end
	local ok, stats = pcall(calcLib.buildSkillInstanceStats, { level = s.level, quality = 0 }, e, e.statSets[1])
	return ok and stats.skill_desired_initial_amount and stats.first_X_minions_have_0_base_spirit_reservation
		and math.min(stats.skill_desired_initial_amount, stats.first_X_minions_have_0_base_spirit_reservation) or nil
end
-- Worth a skill group of its own in a hypothetical?
local function comesAlong(s, on)
	local e = data.skills[s.skillId]
	if not e then return nil end
	local free = freeMinions(s)
	if free and build.calcsTab.mainOutput.Army then return true, free end
	return on and e.skillTypes[SkillType.HasReservation] and true or nil, free
end
local function grantedGroup(s, item, slotName, free)
	local g = { label = "", enabled = true, source = s.source, sourceItem = item, slot = slotName, noSupports = s.noSupports, groupCount = free, gemList = { {
		skillId = s.skillId, nameSpec = data.skills[s.skillId].name, fromItem = true, level = s.level, sourceLevel = s.level, quality = 0, enabled = true, count = 1,
		corrupted = false, corruptLevel = 0, enableGlobal1 = true, enableGlobal2 = true, noSupports = s.noSupports, noReservation = s.noReservation,
		triggered = s.triggered, triggerChance = s.triggerChance,
	} } }
	build.skillsTab:ProcessSocketGroup(g)
	g.armyPart = free and true or nil
	g.needsSpirit = not free or nil
	return g
end
local function swapSkills(slotName, old, new, undo, on)
	local list, brings = build.skillsTab.socketGroupList, {}
	for _, s in ipairs(new and new.grantedSkills or {}) do brings[s.skillId] = s end
	for i, g in ipairs(list) do
		local gem = g.gemList[1]
		local s = gem and brings[gem.skillId]
		if not old or not g.sourceItem or g.slot ~= slotName or not gem then
		elseif s then
			brings[gem.skillId] = nil
			local level, from, item = gem.level, gem.sourceLevel, g.sourceItem
			if g.enabled ~= false and s.level then
				undo[#undo + 1] = function() gem.level, gem.sourceLevel = level, from end
				gem.level, gem.sourceLevel = s.level, from and s.level
			end
		elseif g.enabled ~= false and i ~= build.mainSocketGroup then
			undo[#undo + 1] = function() g.enabled = true end
			g.enabled = false
		end
	end
	for _, s in ipairs(new and new.grantedSkills or {}) do
		local add, free = nil, nil
		if brings[s.skillId] then add, free = comesAlong(s, on) end
		if add then
			local g = grantedGroup(s, new, slotName, free)
			undo[#undo + 1] = function() for k = #list, 1, -1 do if list[k] == g then table.remove(list, k) end end end
			list[#list + 1] = g
		end
	end
end
-- The character with `item` in a slot (nil = empty), by PoB's calculator.
local function tryOn(calcFunc, slotName, item)
	local slot, undo = build.itemsTab.slots[slotName], {}
	swapSkills(slotName, slot and build.itemsTab.items[slot.selItemId], item, undo)
	local ok, out = pcall(calcFunc, { repSlotName = slotName, repItem = item })
	for j = #undo, 1, -1 do undo[j]() end
	if not ok then error(out, 0) end
	return out
end

function Bridge.state()
	local specs, sets, skillSets = {}, {}, {}
	for i, spec in ipairs(build.treeTab.specList) do specs[#specs + 1] = { id = i, title = spec.title or ("Tree " .. i) } end
	for _, id in ipairs(build.itemsTab.itemSetOrderList) do
		local s = build.itemsTab.itemSets[id]
		sets[#sets + 1] = { id = id, title = s.title or "Default" }
	end
	local mainSkill
	local env = build.calcsTab.mainEnv
	if env and env.player and env.player.mainSkill and env.player.mainSkill.activeEffect then
		mainSkill = env.player.mainSkill.activeEffect.grantedEffect.name
	end
	local equipped = {}
	for _, slotName in ipairs(MAIN_SLOTS) do
		local slot = build.itemsTab.slots[slotName]
		local item = slot and build.itemsTab.items[slot.selItemId]
		if item then equipped[slotName] = itemSummary(item) end
	end
	return {
		level = build.characterLevel, className = build.spec.curClassName, ascendancy = build.spec.curAscendClassName,
		activeSpec = build.treeTab.activeSpec, specs = specs, itemSets = sets, activeItemSet = build.itemsTab.activeItemSetId,
		mainSkill = mainSkill, stats = pick(build.calcsTab.mainOutput), army = Army.report(build.calcsTab.mainOutput), equipped = equipped,
		pointsUsed = build.spec.allocNodes and (function() local n = 0 for _ in pairs(build.spec.allocNodes) do n = n + 1 end return n end)() or nil,
	}
end

function Bridge.load(a)
	loadBuildFromXML(a.xml, "helper")
	if build.calcsTab.mainOutput.Army then recalc() end -- which minions fight along
	return Bridge.state()
end

function Bridge.configure(a)
	if a.spec and build.treeTab.specList[a.spec] then build.treeTab:SetActiveSpec(a.spec) end
	if a.itemSet and build.itemsTab.itemSets[a.itemSet] then build.itemsTab:SetActiveItemSet(a.itemSet) end
	if a.level then
		build.characterLevel = math.min(math.max(math.floor(a.level), 1), 100)
		build.characterLevelAutoMode = false
	end
	recalc()
	return Bridge.state()
end

-- Replace the build's gear with the player's real items. items = { [slotName] = rawText }.
function Bridge.equip(a)
	local itemsTab = build.itemsTab
	local errors = {}
	if a.clear then
		for _, slotName in ipairs(MAIN_SLOTS) do
			local slot = itemsTab.slots[slotName]
			if slot and slot.selItemId ~= 0 and not a.items[slotName] then slot:SetSelItemId(0) end
		end
	end
	for _, slotName in ipairs(MAIN_SLOTS) do
		local raw = (a.items or {})[slotName]
		if raw then
			local item, err = newItem(raw)
			if item then
				itemsTab:AddItem(item, true)
				itemsTab.slots[slotName]:SetSelItemId(item.id)
			else
				errors[slotName] = err
			end
		end
	end
	itemsTab:PopulateSlots()
	recalc()
	local st = Bridge.state()
	st.errors = errors
	return st
end

-- PoB's own item comparison: stats of the whole character with the item swapped in.
function Bridge.compare(a)
	local item, err = tryItem(a.raw)
	if not item then return { error = err } end
	local itemsTab = build.itemsTab
	local slots = {}
	if a.slot then slots = { a.slot }
	else
		local primary = primarySlot(item)
		if primary == "Ring 1" then slots = { "Ring 1", "Ring 2" } else slots = { primary } end
	end
	local calcFunc, baseOut = miscCalc()
	local results = {}
	for _, slotName in ipairs(slots) do
		local valid = itemsTab:IsItemValidForSlot(item, slotName)
		local out = tryOn(calcFunc, slotName, item)
		local cur = itemsTab.slots[slotName] and itemsTab.items[itemsTab.slots[slotName].selItemId]
		results[#results + 1] = { slot = slotName, valid = valid, stats = checkWearable(pick(out), out, slotName, item), current = itemSummary(cur) }
	end
	return { item = itemSummary(item), base = pick(baseOut), results = results }
end

-- What each unique mod on your gear is worth: for every unique you wear, your stats with that one mod removed,
-- and the skills that mod grants (gone with it). Rares need no breakdown: their mods are what the comparison counts.
local function skillNames(item)
	local names = {}
	for _, g in ipairs(item and item.grantedSkills or {}) do
		local e = data.skills[g.skillId]
		names[#names + 1] = e and e.name or g.skillId
	end
	return names
end
function Bridge.uniqueMods()
	local itemsTab = build.itemsTab
	local calcFunc, baseOut = miscCalc()
	local res = { base = pick(baseOut), slots = {} }
	for _, slotName in ipairs(MAIN_SLOTS) do
		local slot = itemsTab.slots[slotName]
		local cur = slot and itemsTab.items[slot.selItemId]
		if cur and cur.rarity == "UNIQUE" then
			local had = skillNames(cur)
			local mods = {}
			for i, l in ipairs(cur.explicitModLines or {}) do
				local ok, copy = pcall(tryItem, cur:BuildRaw(), "without" .. i, function(raw)
					local c = new("Item"):Item(raw)
					table.remove(c.explicitModLines, i)
					c:BuildAndParseRaw()
					return c
				end)
				if ok and copy then
					local left = {}
					for _, n in ipairs(skillNames(copy)) do left[n] = true end
					local lost = {}
					for _, n in ipairs(had) do if not left[n] then lost[#lost + 1] = n end end
					mods[#mods + 1] = { text = l.line, without = pick(tryOn(calcFunc, slotName, copy)), skills = lost }
				end
			end
			res.slots[slotName] = { name = cur.title or cur.name, skills = had, mods = mods }
		end
	end
	return res
end

-- For each slot: stats with the current item, with the slot empty, and with an "ideal" item (optional).
-- a.slots = { [slotName] = { ideal = rawText|nil, tries = { rawText, ... }|nil } }; tries: other items for the slot, stats in the same order
function Bridge.evaluateSlots(a)
	local calcFunc, baseOut = miscCalc()
	local res = { base = pick(baseOut), slots = {} }
	for slotName, spec in pairs(a.slots or {}) do
		if MAIN[slotName] then
			local entry = { empty = pick(tryOn(calcFunc, slotName, nil)), tries = spec.tries and {} or nil }
			local function with(raw)
				local item = tryItem(raw)
				-- (no off-hand next to a two-hander)
				if not item or not build.itemsTab:IsItemValidForSlot(item, slotName) then return false end
				local out = tryOn(calcFunc, slotName, item)
				return checkWearable(pick(out), out, slotName, item)
			end
			if spec.ideal then entry.ideal = with(spec.ideal) end
			for i, raw in ipairs(spec.tries or {}) do entry.tries[i] = with(raw) end
			res.slots[slotName] = entry
		end
	end
	return res
end

-- Highest level of a gem usable at the given character level (from PoB's gem data).
local function maxGemLevel(gemData, charLevel)
	local ge = gemData and gemData.grantedEffect
	if not ge or not ge.levels then return nil end
	local best
	for lvl, info in pairs(ge.levels) do
		local req = info.levelRequirement or 0
		-- (higher levels only come from "+1 to Level of ..." and corruption)
		if type(lvl) == "number" and lvl <= (gemData.naturalMaxLevel or 20) and req <= charLevel and (not best or lvl > best) then best = lvl end
	end
	return best
end

-- A weapon set point is one point that is spent twice, once in each set. How many allocated passives came with it for nothing
-- (nil = none), so that points can be counted.
local function sharedPoints()
	local _, _, _, _, one, two, three = build.spec:CountAllocNodes()
	local n = one + two + (three or 0) - math.max(one, two, three or 0)
	return n > 0 and n or nil
end
-- The way to a passive with ordinary points: PoB's own may start from passives of one weapon set.
local function normalPath(node)
	local root = node.pathRoot
	if root and (root.allocMode or 0) ~= 0 then return build.spec:GetAllocationPath(node, 0) end
	return node.path
end

-- Skills, passives and gear of the loaded character in a comparable form.
function Bridge.details()
	local groups = {}
	for i, g in ipairs(build.skillsTab.socketGroupList) do
		local gems = {}
		for _, gi in ipairs(g.gemList or {}) do
			local ge = gi.gemData and gi.gemData.grantedEffect
			local lvlInfo = ge and ge.levels and ge.levels[gi.level or 1]
			gems[#gems + 1] = {
				name = gi.nameSpec, level = gi.level, quality = gi.quality, enabled = gi.enabled ~= false,
				support = (ge and ge.support) and true or false,
				maxLevel = maxGemLevel(gi.gemData, build.characterLevel),
				reqLevel = lvlInfo and lvlInfo.levelRequirement or 0, -- character level needed for this gem at this level/tier
				-- character level the skill exists from: it is cut from an uncut gem of at least its tier
				minLevel = ge and not ge.support and ge.levels and (ge.levels[math.max(gi.gemData.Tier or 1, 1)] or {}).levelRequirement or 0,
			}
		end
		groups[#groups + 1] = { index = i, label = g.label, enabled = g.enabled ~= false, slot = g.slot, gems = gems, main = (i == build.mainSocketGroup),
			fromItem = g.source ~= nil }
	end
	local nodes, ids, counts = {}, {}, { normal = 0, notable = 0, keystone = 0, ascendancy = 0 }
	for id, node in pairs(build.spec.allocNodes) do
		if node.type ~= "ClassStart" and node.type ~= "AscendClassStart" then
			ids[#ids + 1] = id
			if node.ascendancyName then counts.ascendancy = counts.ascendancy + 1
			elseif node.type == "Keystone" then counts.keystone = counts.keystone + 1
			elseif node.type == "Notable" then counts.notable = counts.notable + 1
			else counts.normal = counts.normal + 1 end
			if node.type == "Notable" or node.type == "Keystone" or node.ascendancyName then
				local sd = {}
				for _, l in ipairs(node.sd or {}) do sd[#sd + 1] = l end
				nodes[#nodes + 1] = { id = id, name = node.dn, type = node.type, ascendancy = node.ascendancyName, stats = sd }
			end
		end
	end
	counts.shared = sharedPoints()
	local items = {}
	for _, slotName in ipairs(MAIN_SLOTS) do
		local slot = build.itemsTab.slots[slotName]
		local item = slot and build.itemsTab.items[slot.selItemId]
		if item then items[slotName] = { raw = item:BuildRaw(), summary = itemSummary(item) } end
	end
	-- what asks for the most of each attribute
	local needs = {}
	for _, attr in ipairs(ATTRS) do
		local by = build.calcsTab.mainOutput["Req" .. attr .. "Item"]
		if by then needs[attr] = by.sourceItem and (by.sourceItem.title or by.sourceItem.name) or by.sourceGem and by.sourceGem.nameSpec or "Your support gems" end
	end
	table.sort(ids)
	table.sort(nodes, function(x, y) return x.id < y.id end)
	return { needs = needs, level = build.characterLevel, groups = groups, mainSocketGroup = build.mainSocketGroup, nodes = nodes, nodeIds = ids, counts = counts, items = items }
end

-- Stats if the given passive nodes were added (or removed), one calculation per node.
-- a = { add = {ids...}, remove = {ids...} }
function Bridge.nodeImpact(a)
	local calcFunc, baseOut = miscCalc()
	local res = { base = pick(baseOut), add = {}, remove = {}, path = {}, pathStats = {}, pathIds = {} }
	for _, id in ipairs(a.add or {}) do
		local node = build.spec.nodes[tonumber(id)] or build.spec.nodes[id]
		if node then
			local alone = pick(calcFunc({ addNodes = { [node] = true } }))
			res.add[tostring(id)] = alone
			-- realistic cost: allocate the whole path from your current tree to this node
			local path = normalPath(node)
			if path and #path > 0 then
				local set, ids = {}, {}
				for _, pn in ipairs(path) do set[pn] = true; ids[#ids + 1] = pn.id end
				res.path[tostring(id)] = #path
				res.pathIds[tostring(id)] = ids
				res.pathStats[tostring(id)] = #path == 1 and set[node] and alone or pick(calcFunc({ addNodes = set }))
			end
		end
	end
	for _, id in ipairs(a.remove or {}) do
		local node = build.spec.allocNodes[tonumber(id)] or build.spec.allocNodes[id]
		if node then res.remove[tostring(id)] = pick(calcFunc({ removeNodes = { [node] = true } })) end
	end
	return res
end

-- Import PoE2's in-game build planner format (.build JSON) with PoB's own importers (tree + skills),
-- then equip items already converted to PoB item text by the caller. a = { json = string, items = { [slot] = raw }, mainSkill = n }
function Bridge.importBuildFile(a)
	local BuildExportPoE2 = require("Modules.BuildExportPoE2")
	local buildTable, _, err = dkjson.decode(a.json)
	if type(buildTable) ~= "table" then error("Invalid .build file: " .. tostring(err)) end
	newBuild()
	local unknownPassives, disconnected, foundAsc = BuildExportPoE2.ImportTree(build.spec, buildTable)
	build.spec.title = type(buildTable.name) == "string" and buildTable.name or nil
	local skillsTab = build.skillsTab
	local skillSet = skillsTab.skillSets[skillsTab.activeSkillSetId]
	local unknownGems = BuildExportPoE2.ImportSkills(skillsTab, skillSet, buildTable)
	-- apply "Level 20, 20% Quality" from the file to the active gem of each group
	local i = 0
	for _, skill in ipairs(buildTable.skills or {}) do
		local group = skillSet.socketGroupList[i + 1]
		if group and group.gemList[1] then
			i = i + 1
			local txt = type(skill.additional_text) == "string" and skill.additional_text or ""
			local lvl, q = txt:match("Level (%d+)"), txt:match("(%d+)%% Quality")
			for gi, gem in ipairs(group.gemList) do
				if gi == 1 and lvl then gem.level = tonumber(lvl) end
				if gi == 1 and q then gem.quality = tonumber(q) end
			end
			skillsTab:ProcessSocketGroup(group)
		end
	end
	skillsTab.socketGroupList = skillSet.socketGroupList
	build.mainSocketGroup = a.mainSkill or 1
	build.calcsTab.input.skill_number = build.mainSocketGroup
	local equip = Bridge.equip({ items = a.items or {} })
	equip.warnings = {
		unknownPassives = unknownPassives, disconnected = disconnected, foundAscendancy = foundAsc, unknownGems = unknownGems,
	}
	return equip
end

-- Config changes can set hidden defaults ("placeholders", e.g. boss presets set enemy stats), so snapshot/restore the whole set
-- and let PoB settle with two passes (apply functions run during BuildModList and may change placeholders).
local function activeConfigSet() return build.configTab.configSets[build.configTab.activeConfigSetId] end
local function snapshotConfig()
	local cs = activeConfigSet()
	return { input = copyTable(cs.input), placeholder = copyTable(cs.placeholder or {}), custom = copyTable(cs.customModsList or {}) }
end
local function restoreConfig(s)
	local cs = activeConfigSet()
	wipeTable(cs.input); for k, v in pairs(s.input) do cs.input[k] = v end
	cs.placeholder = cs.placeholder or {}
	wipeTable(cs.placeholder); for k, v in pairs(s.placeholder) do cs.placeholder[k] = v end
	cs.customModsList = copyTable(s.custom)
end
local function settleConfig()
	build.configTab:BuildModList()
	build.configTab:BuildModList()
end
local function settle()
	settleConfig()
	recalc()
end

-- Import a character from the PoE API JSON (what PoB's "Import from account" downloads) using PoB's own importer.
-- Then pick the main skill as the socket group with the highest DPS (PoB does not choose one on import).
local loaded -- the character PoB holds: { json, config as it was after the import, answer }; nil once something else changed it
function Bridge.loadCharacter(a)
	if loaded and loaded.json == a.json then
		-- same character again (another act, another kind of fight): only the configuration has to go back
		restoreConfig(loaded.config)
		settle()
		local st = Bridge.state()
		st.characterName, st.league = loaded.name, loaded.league
		return st
	end
	loaded = nil
	local data, _, err = dkjson.decode(a.json)
	if type(data) ~= "table" then error("Invalid character JSON: " .. tostring(err)) end
	local char = data.character or data
	newBuild()
	local importTab = build.importTab
	if importTab.controls.charImportTreeClearJewels then importTab.controls.charImportTreeClearJewels.state = true end
	if importTab.controls.charImportItemsClearItems then importTab.controls.charImportItemsClearItems.state = true end
	if importTab.controls.charImportItemsClearSkills then importTab.controls.charImportItemsClearSkills.state = true end
	if char.passives then importTab:ImportPassiveTreeAndJewels(char) end
	importTab:ImportItemsAndSkills(char)
	if char.level then build.characterLevel = char.level; build.characterLevelAutoMode = false end
	recalc()
	-- choose main skill by DPS
	Army.solo = true
	local dps, minions, skills, own, theirs, many = {}, 0, 0, 0, 0, 0
	for i, g in ipairs(build.skillsTab.socketGroupList) do
		if g.enabled ~= false and not g.source and g.gemList and g.gemList[1] then
			build.mainSocketGroup = i
			build.calcsTab.input.skill_number = i
			local o = quick()
			local d = (o.FullDPS and o.FullDPS > 0 and o.FullDPS) or o.CombinedDPS or o.TotalDPS or 0
			dps[#dps + 1] = { i = i, dps = d, minion = o.MinionDPS }
			if d == d then
				if not o.MinionDPS then own = math.max(own, d)
				else theirs = math.max(theirs, d); if o.MinionRoom then many = math.max(many, d) end end
			end
			if d > 0 then skills, minions = skills + 1, minions + (o.MinionDPS and 1 or 0) end
		end
	end
	Army.solo = false
	-- Minions are often helpers, with long cooldowns or a command to wait for. A character whose damaging skills are mostly minions
	-- plays with those; for anyone else it takes a crowd that does clearly more than the character's own best skill.
	local weight = (minions * 2 >= skills and theirs * 2 or many * 0.5) >= own and 1e6 or 1e-6
	local best, bestDps = build.mainSocketGroup, -1
	for _, s in ipairs(dps) do
		local d = s.dps * (s.minion and weight or 1)
		if d == d and d > bestDps then best, bestDps = s.i, d end
	end
	build.mainSocketGroup = best
	build.calcsTab.input.skill_number = best
	recalc()
	local st = Bridge.state()
	st.characterName = char.name
	st.league = char.league
	loaded = { json = a.json, config = snapshotConfig(), name = char.name, league = char.league }
	return st
end

-- ───────── combat understanding ─────────
local CONFIG_OPTIONS
local function configOptions()
	if not CONFIG_OPTIONS then CONFIG_OPTIONS = LoadModule("Modules/ConfigOptions") end
	return CONFIG_OPTIONS
end
local function asList(x) if type(x) == "table" then return x end return { x } end
local function stripColor(s) return ((s or ""):gsub("%^x%x%x%x%x%x%x", ""):gsub("%^%d", "")) end
local function configInput() return build.configTab.input end

-- PoE2 output names (PoB-PoE2): buildup-based freeze/electrocute, current chill/shock magnitudes, armour break per hit.
local AILMENT_KEYS = { "CurrentChill", "MaximumChill", "FreezeBuildupAvg", "FreezeDurationMod", "CurrentShock", "MaximumShock", "ElectrocuteBuildupAvg",
	"IgniteChance", "IgniteDPS", "BleedChance", "BleedDPS", "PoisonChance", "PoisonDPS", "TotalDot", "ArmourBreakPerHit", "HitChance", "CritChance" }

-- What the main skill does, and which situational options matter for this build (PoB's own relevance logic, as its Config tab uses).
function Bridge.combat()
	local env = build.calcsTab.mainEnv
	local out = build.calcsTab.mainOutput
	local ms = env.player.mainSkill
	local flags = (ms and ms.activeEffect and ms.activeEffect.statSet and ms.activeEffect.statSet.skillFlags) or (ms and ms.skillFlags) or {}
	local relevant = {}
	for _, v in ipairs(configOptions()) do
		if v.var and v.type == "check" then
			local used, sources = false, {}
			local function check(map, names)
				for _, c in ipairs(asList(names)) do
					local mods = map and map[c]
					if mods then
						used = true
						for _, m in ipairs(mods) do
							if m.source and m.source ~= "" and not sources[m.source] then
								sources[m.source] = true
								sources[#sources + 1] = m.source
							end
						end
					end
				end
			end
			if v.ifCond then check(env.conditionsUsed, v.ifCond) end
			if v.ifEnemyCond then check(env.enemyConditionsUsed, v.ifEnemyCond) end
			local ifFlag = v.ifPlayerFlag or v.ifFlag
			if ifFlag and ms then
				for _, f in ipairs(asList(ifFlag)) do
					if flags[f] or ms.skillModList:Flag(nil, f) then used = true end
				end
			end
			if used then
				-- PoB collects them in no fixed order; what you wear or picked says more than "Config"
				local list = {}
				table.sort(sources, function(x, y)
					if (x == "Config") ~= (y == "Config") then return y == "Config" end
					return x < y
				end)
				for i = 1, math.min(4, #sources) do list[i] = sources[i] end
				sources = list
				relevant[#relevant + 1] = { var = v.var, label = stripColor(v.label), enemy = (v.ifEnemyCond ~= nil) or (v.var:match("^conditionEnemy") ~= nil), on = configInput()[v.var] == true, sources = sources }
			end
		end
	end
	local types = {}
	local hits = out.Army and out.Minion or out -- who does the damage
	for _, t in ipairs({ "Physical", "Fire", "Cold", "Lightning", "Chaos" }) do
		local v = hits[t .. "StoredCombinedAvg"]
		if finite(v) then types[t] = v end
	end
	local ail = {}
	for _, k in ipairs(AILMENT_KEYS) do if finite(hits[k]) then ail[k] = hits[k] end end
	local f = {}
	for _, k in ipairs({ "attack", "spell", "projectile", "melee", "area", "hit", "duration", "totem", "trap", "mine", "minion", "brand" }) do f[k] = flags[k] and true or false end
	return {
		skill = ms and ms.activeEffect and ms.activeEffect.grantedEffect.name or nil,
		flags = f, types = types, ailments = ail, relevant = relevant, stats = pick(out),
		enemyIsBoss = configInput().enemyIsBoss,
	}
end

local function applyValues(values)
	local input = activeConfigSet().input
	for k, v in pairs(values or {}) do if v == false then input[k] = nil else input[k] = v end end
end

-- Stats under several sets of configuration values; the current configuration is restored afterwards.
-- a = { sets = { { name = "...", values = { conditionEnemyFrozen = true, ... } }, ... } }
function Bridge.scenarios(a)
	local snap = snapshotConfig()
	local res = {}
	for _, set in ipairs(a.sets or {}) do
		applyValues(set.values)
		settleConfig()
		res[#res + 1] = { name = set.name, stats = quick() }
		restoreConfig(snap)
	end
	settleConfig()
	return { base = quick(), sets = res }
end

-- Measure stat lines by adding each one as a temporary PoB custom modifier. a = { lines = { "25% increased Cold Damage", ... } }
function Bridge.probeStats(a)
	local snap = snapshotConfig()
	local cs = activeConfigSet()
	settleConfig()
	local res = { base = quick(), lines = {} }
	for i, line in ipairs(a.lines or {}) do
		cs.customModsList = copyTable(snap.custom)
		table.insert(cs.customModsList, { title = "__probe", enabled = true, text = line })
		build.configTab:BuildModList()
		res.lines[i] = quick()
	end
	restoreConfig(snap)
	settleConfig()
	stale = true
	return res
end

-- Dev helper: output keys matching a Lua pattern (for discovering PoB output names).
function Bridge.outputKeys(a)
	local t = {}
	for k, v in pairs(build.calcsTab.mainOutput) do
		if type(k) == "string" and k:match(a.pattern or ".") and (type(v) == "number" or type(v) == "boolean") then t[k] = finite(v) and v or tostring(v) end
	end
	return t
end

-- A copy of socket group `old` holding the gems written in `text` (PoB paste format). Gems the group already has keep their
-- own settings (chosen stat set, minion, corruption…), only level and quality change.
local function regroup(old, text)
	local g = copyTable(old, true)
	g.gemList = {}
	local used = {}
	for line in text:gmatch("[^\r\n]+") do
		local name, level, quality = line:match("^%s*(.-)%s+(%d+)/(%d+)")
		if name and name ~= "" then
			local gi
			for _, x in ipairs(old.gemList) do
				if x.nameSpec == name and not used[x] then used[x] = true; gi = copyTable(x, true); break end
			end
			gi = gi or { asked = name, nameSpec = name, enabled = true, count = 1, enableGlobal1 = true, enableGlobal2 = true, corrupted = false, corruptLevel = 0 }
			gi.level, gi.quality = tonumber(level), tonumber(quality)
			g.gemList[#g.gemList + 1] = gi
		end
	end
	build.skillsTab:ProcessSocketGroup(g)
	local active = false
	for _, gi in ipairs(g.gemList) do
		local ge = gi.gemData and gi.gemData.grantedEffect or gi.grantedEffect
		if gi.asked and not ge then error("no gem called " .. gi.asked) end -- (one PoB doesn't know that was there before is fine)
		-- PoB counts support gems for the attribute requirement (+5 each) from this field, which only its main pass sets
		if not ge then
		elseif ge.support then gi.supportEffect = { grantedEffect = ge } else active = true end
	end
	if not active then error("no skill gem in the group") end
	return g
end

-- Stats with each of several skill setups as the main skill (PoB paste format), measured one by one and reverted.
-- a = { texts = { "Permafrost Bolts 9/0  1\nIce Bite II 1/0  1", ... } }
function Bridge.evalGroups(a)
	local st = build.skillsTab
	local groups = st.socketGroupList
	local prevMain = build.mainSocketGroup
	-- the group the character already has this skill in, the main one first
	local function own(name)
		local function has(g)
			for _, gi in ipairs(g and g.gemList or {}) do if gi.nameSpec == name then return true end end
		end
		if has(groups[prevMain]) then return prevMain end
		for i, g in ipairs(groups) do if has(g) then return i end end
	end
	local out = {}
	for i, text in ipairs(a.texts or {}) do
		local at = own(text:match("^%s*(.-)%s+%d+/%d+") or "")
		local old = at and groups[at]
		local ok, new = pcall(regroup, old or { enabled = true, gemList = {}, mainActiveSkill = 1, mainActiveSkillCalcs = 1 }, text)
		if ok then
			at = at or #groups + 1
			groups[at] = new
			build.mainSocketGroup, build.calcsTab.input.skill_number = at, at
			out[i] = quick()
			groups[at] = old
		else
			out[i] = false
		end
	end
	build.mainSocketGroup = prevMain
	build.calcsTab.input.skill_number = prevMain
	stale = true
	return { results = out }
end

-- ───────── passive tree ─────────
local TYPE_CODE = { Notable = "N", Keystone = "K", Mastery = "M", ClassStart = "C", AscendClassStart = "A", Socket = "S" }

-- The whole tree for drawing: positions, kinds, names, stats and connections (from PoB's own tree data).
function Bridge.treeLayout()
	local nodes, edges, seen = {}, {}, {}
	local eo = {}
	local order = {}
	for id in pairs(build.spec.nodes) do order[#order + 1] = id end
	table.sort(order)
	for _, id in ipairs(order) do
		local node = build.spec.nodes[id]
		if node.x and node.y and node.type ~= "OnlyImage" then
			local sd = {}
			for _, l in ipairs(node.sd or {}) do sd[#sd + 1] = l end
			nodes[#nodes + 1] = {
				id = id, x = math.floor(node.x + 0.5), y = math.floor(node.y + 0.5), t = TYPE_CODE[node.type] or "n",
				a = node.ascendancyName, name = node.dn, sd = sd, attr = node.isAttribute or nil, ic = node.icon,
				-- cluster centre + orbit: links on the same orbit of a cluster are drawn as arcs (like PoB)
				gx = node.group and node.group.x, gy = node.group and node.group.y, o = node.o,
			}
			for _, other in ipairs(node.linked or {}) do
				if other.x and other.type ~= "OnlyImage" then
					local key = id < other.id and (id .. "-" .. other.id) or (other.id .. "-" .. id)
					if not seen[key] then
						seen[key] = true
						-- connection.orbit (PoE2 tree data): non-zero = arc of that orbit's radius; sign = side
						local orb = 0
						for _, cn in pairs(node.connections or {}) do if cn.id == other.id then orb = cn.orbit or 0 end end
						if orb == 0 then for _, cn in pairs(other.connections or {}) do if cn.id == id then orb = -(cn.orbit or 0) end end end
						edges[#edges + 1] = { id, other.id }
						eo[#eo + 1] = orb
					end
				end
			end
		end
	end
	return { version = build.spec.treeVersion, nodes = nodes, edges = edges, eo = eo, radii = build.spec.tree.orbitRadii }
end

-- Every unallocated notable/keystone within maxDist points of your tree, valued with its whole path (PoB calculation).
function Bridge.nearbyNotables(a)
	local maxDist = a.maxDist or 6
	local calcFunc, baseOut = miscCalc()
	local list, paths = {}, {}
	for id, node in pairs(build.spec.nodes) do
		if not build.spec.allocNodes[id] and (node.type == "Notable" or node.type == "Keystone") and not node.ascendancyName
			and node.pathDist and node.pathDist > 0 and node.pathDist <= maxDist and node.path and #node.path > 0 then
			local path = normalPath(node)
			if path and #path <= maxDist then list[#list + 1], paths[node] = node, path end
		end
	end
	table.sort(list, function(x, y) if #paths[x] ~= #paths[y] then return #paths[x] < #paths[y] end return x.id < y.id end)
	local out = {}
	for i = 1, math.min(#list, a.limit or 40) do
		local node = list[i]
		local set, ids = {}, {}
		for _, pn in ipairs(paths[node]) do set[pn] = true; ids[#ids + 1] = pn.id end
		local sd = {}
		for _, l in ipairs(node.sd or {}) do sd[#sd + 1] = l end
		out[#out + 1] = { id = node.id, name = node.dn, type = node.type, pathLen = #ids, pathIds = ids, stats = sd, pathStats = pick(calcFunc({ addNodes = set })) }
	end
	return { base = pick(baseOut), notables = out }
end

-- Allocated passives that are not in the build: refundable branches (with what you'd lose) vs connectors you need.
-- Uses PoB's node.depends (the passives that would be deallocated together with a node). a = { planIds = { ... } }
function Bridge.refundCandidates(a)
	local inPlan = {}
	for _, id in ipairs(a.planIds or {}) do inPlan[tonumber(id)] = true end
	local calcFunc, baseOut = miscCalc()
	local out = {}
	for id, node in pairs(build.spec.allocNodes) do
		-- a passive of one weapon set does nothing for a skill used with the other: that says nothing about its worth
		local oneSet = false
		for _, dep in ipairs(node.depends or { node }) do oneSet = oneSet or (dep.allocMode or 0) ~= 0 end
		if not inPlan[id] and not oneSet and node.type ~= "ClassStart" and node.type ~= "AscendClassStart" then
			local branch, keeps = {}, {}
			for _, dep in ipairs(node.depends or { node }) do
				if inPlan[dep.id] then keeps[#keeps + 1] = dep else branch[#branch + 1] = dep end
			end
			local entry = { id = id, name = node.dn, type = node.type, ascendancy = node.ascendancyName }
			if #keeps > 0 then
				table.sort(keeps, function(x, y) return (x.type == "Notable" and 0 or 1) < (y.type == "Notable" and 0 or 1) end)
				entry.connector = true
				entry.keeps = {}
				for i = 1, math.min(3, #keeps) do entry.keeps[i] = keeps[i].dn end
			else
				local set, ids = {}, {}
				for _, n in ipairs(branch) do set[n] = true; ids[#ids + 1] = n.id end
				entry.branchIds = ids
				entry.without = pick(calcFunc({ removeNodes = set }))
			end
			out[#out + 1] = entry
		end
	end
	table.sort(out, function(x, y) return x.id < y.id end)
	return { base = pick(baseOut), nodes = out }
end

-- Classes and ascendancies known to this PoB version (for building a character without a PoB code).
function Bridge.classes()
	local out = {}
	for name, id in pairs(build.spec.tree.classNameMap) do
		local cls = build.spec.tree.classes[id]
		local asc = {}
		for i, a in pairs(cls.classes or {}) do if i ~= 0 and a.name then asc[#asc + 1] = a.name end end
		table.sort(asc)
		out[#out + 1] = { name = name, ascendancies = asc }
	end
	table.sort(out, function(x, y) return x.name < y.name end)
	return out
end

-- Fresh character: class (+ascendancy), skill groups in PoB's socket-group paste format ("Spark 10/0  1\nLightning Infusion 1/0  1").
function Bridge.newBuild(a)
	newBuild()
	local tree = build.spec.tree
	local classId = tree.classNameMap[a.className or ""]
	if not classId then error("Unknown class: " .. tostring(a.className)) end
	build.spec:SelectClass(classId)
	if a.ascendancy and a.ascendancy ~= "" then
		for id, asc in pairs(tree.classes[classId].classes or {}) do
			if asc.name == a.ascendancy then build.spec:SelectAscendClass(id) end
		end
	end
	for _, group in ipairs(a.skills or {}) do build.skillsTab:PasteSocketGroup(group) end
	build.mainSocketGroup = 1
	build.calcsTab.input.skill_number = 1
	if a.level then build.characterLevel = a.level; build.characterLevelAutoMode = false end
	recalc()
	return Bridge.state()
end

-- Campaign resistance penalty etc. (PoB Configuration tab variables)
function Bridge.setConfig(a)
	applyValues(a.values)
	settle()
	return Bridge.state()
end

function Bridge.exportXML()
	plain = true -- the file lists what PoB's breakdown pass finds
	pcall(recalc)
	plain = false
	return { xml = build:SaveDB("code") }
end

-- Uniques wearable at a.level (gear only: no jewels, flasks, charms), for the "uniques worth getting" finder.
function Bridge.uniques(a)
	local out = {}
	local skip = { Jewel = true, Flask = true, Charm = true, Relic = true, Tablet = true, Waystone = true, SoulCore = true }
	for ty, list in pairs(data.uniques or {}) do
		if not skip[ty] then
			for _, raw in pairs(list) do
				local ok, item = pcall(function() return new("Item"):Item(raw, "UNIQUE", true) end)
				if ok and item and item.base and item.name then
					local req = (item.requirements and item.requirements.level) or (item.base.req and item.base.req.level) or 0
					if req <= (a.level or 100) then
						out[#out + 1] = { name = item.title or item.name, base = item.baseName or "", type = item.base.type or ty, req = req, raw = raw }
					end
				end
			end
		end
	end
	table.sort(out, function(x, y) if x.req ~= y.req then return x.req > y.req end return x.name .. x.base < y.name .. y.base end)
	return out
end

-- An item's text as PoB writes it: sockets and the runes in them by name, whatever text it was read from.
function Bridge.itemText(a)
	local item, err = newItem(a.raw)
	if not item then return { error = err } end
	return { raw = item:BuildRaw() }
end
function Bridge.parseItem(a)
	local item, err = newItem(a.raw)
	if not item then return { error = err } end
	local sum = itemSummary(item)
	-- a flask or charm with its modifiers, to check the app's own reading (flask.rs)
	local f, c = item.base.flask and item.flaskData, item.base.charm and item.charmData
	if f or c then
		local d = f or c
		sum.flask = { amount = d.lifeTotal or d.manaTotal or 0, secs = d.duration, instant = d.instantPerc or 0, charges = d.chargesMax, perUse = d.chargesUsed }
	end
	return sum
end

-- Item data for the assistant's item engine (prefix/suffix mods with tiers and weights, gear bases, runes),
-- read from this PoB checkout's own data files. Same shape as data/gamedata.json.
local GEAR_BASE_FILES = { "amulet", "axe", "belt", "body", "boots", "bow", "claw", "crossbow", "dagger", "flail", "focus", "gloves",
	"helmet", "mace", "quiver", "ring", "sceptre", "shield", "spear", "staff", "sword", "talisman", "wand" }
function Bridge.gameData()
	local function lines(t)
		local out = {}
		for _, x in ipairs(t) do if type(x) == "string" then out[#out + 1] = x end end
		return out
	end
	local mods = {}
	for id, m in pairs(LoadModule("Data/ModItem")) do
		if type(m) == "table" and (m.type == "Prefix" or m.type == "Suffix") then
			local x = lines(m)
			if #x > 0 then
				local w = {}
				for i, k in ipairs(m.weightKey or {}) do w[#w + 1] = { k, (m.weightVal or {})[i] or 0 } end
				mods[#mods + 1] = { id = id, t = m.type == "Prefix" and "P" or "S", a = m.affix or "", g = m.group or id, l = m.level or 1, x = x, w = w, tg = m.modTags or {} }
			end
		end
	end
	table.sort(mods, function(p, q) return p.id < q.id end)
	local bases = {}
	for _, f in ipairs(GEAR_BASE_FILES) do
		local tbl = {}
		LoadModule("Data/Bases/" .. f)(tbl)
		local names = {}
		for k in pairs(tbl) do names[#names + 1] = k end
		table.sort(names)
		for _, k in ipairs(names) do
			local b = tbl[k]
			if type(b) == "table" and b.name and not b.hidden then
				local tags = {}
				for t, on in pairs(b.tags or {}) do if on then tags[#tags + 1] = t end end
				table.sort(tags)
				local req = b.req or {}
				bases[#bases + 1] = {
					n = b.name, ty = b.type, st = b.subType or "", tags = tags, imp = b.implicit or "", sk = b.socketLimit or 0,
					req = { l = req.level or 1, s = req.str or 0, d = req.dex or 0, i = req.int or 0 },
					ar = b.armour and { a = b.armour.Armour or 0, e = b.armour.Evasion or 0, es = b.armour.EnergyShield or 0, bl = b.armour.BlockChance or 0 } or nil,
					wp = b.weapon and { mn = b.weapon.PhysicalMin or 0, mx = b.weapon.PhysicalMax or 0, cr = b.weapon.CritChanceBase or 0, aps = b.weapon.AttackRateBase or 0 } or nil,
					sp = b.spirit or 0,
				}
			end
		end
	end
	local runes = {}
	local runeNames = {}
	local runeTable = LoadModule("Data/ModRunes")
	for name in pairs(runeTable) do runeNames[#runeNames + 1] = name end
	table.sort(runeNames)
	for _, name in ipairs(runeNames) do
		for slot, r in pairs(runeTable[name]) do
			if type(r) == "table" then
				local x = lines(r)
				if #x > 0 then runes[#runes + 1] = { n = name, slot = slot, ty = r.type or "", x = x, l = r.levelReq or 1 } end
			end
		end
	end
	return { mods = mods, bases = bases, runes = runes }
end

-- Essences that turn a magic item rare and add a stat you can count on, for these item classes ("Ring", "Warstaff", "TowerShield"):
-- what each gives, and the area level it drops from. (Perfect and corrupted ones take a stat off the item first: left out.)
function Bridge.essences(a)
	local out = {}
	for _, e in pairs(data.essences or {}) do
		if (e.tierLevel or 0) > 1 and not e.name:find("^Perfect") then
			local mods = {}
			for _, class in ipairs(a.classes or {}) do
				local id = e.mods[class]
				local m = id and (data.itemMods.Item[id] or data.itemMods.Exclusive[id])
				if m then
					local x = {}
					for _, line in ipairs(m) do x[#x + 1] = line end
					mods[class] = { id = id, t = m.type == "Prefix" and "P" or m.type == "Suffix" and "S" or "", g = m.group or id, l = m.level or 1, x = x }
				end
			end
			if next(mods) then out[#out + 1] = { name = e.name, kind = e.type, drop = e.tierLevel, mods = mods } end
		end
	end
	table.sort(out, function(p, q) return p.name < q.name end)
	return { essences = out }
end

-- Game data the app needs besides items: gold cost of a passive refund by character level, and every charm and
-- flask base (what it does, when it triggers, the level it needs).
function Bridge.misc()
	local utility = {}
	for _, b in pairs(data.itemBases) do
		if b.type == "Charm" or b.type == "Flask" then
			utility[#utility + 1] = {
				name = b.name, type = b.type, sub = b.subType, implicit = b.implicit, req = b.req and b.req.level or 1,
				buff = b.charm and b.charm.buff or (b.flask and b.flask.buff) or nil,
				duration = (b.charm and b.charm.duration) or (b.flask and b.flask.duration) or nil,
				life = b.flask and b.flask.life or nil, mana = b.flask and b.flask.mana or nil,
				chargesUsed = (b.charm or b.flask or {}).chargesUsed, chargesMax = (b.charm or b.flask or {}).chargesMax,
			}
		end
	end
	table.sort(utility, function(x, y) if x.req ~= y.req then return x.req < y.req end return x.name < y.name end)
	return { respec = data.goldRespecPrices, utility = utility }
end

-- Hypotheticals, each measured on its own against the loaded character, which is left unchanged: see evalPlan.
-- (On its own this appended `group` as an extra main skill: the replaced group's supports and buffs still counted, and the
-- new supports were missing from the attribute requirements.)
function Bridge.whatIf(a) return Bridge.evalPlan(a) end

-- ───────── the brain: joint hypotheticals, reachable passives, legal supports ─────────

-- A passive with its choice already made (unallocated ones have no stats yet). which = "Strength" | "Dexterity" | "Intelligence" on an
-- attribute passive, the name of the choice on an ascendancy passive that has several.
local function withAttribute(node, which)
	local tn = build.spec.tree.nodes[node.id]
	for i, option in ipairs(tn and tn.options or {}) do
		if option.dn == which then
			local n = copyTableSafe(tn, true, true) -- as PassiveSpec:SwitchAttributeNode and SwitchVariantNode do
			build.spec:ReplaceNode(n, option)
			if tn.isMultipleChoiceVariant then n.variantEffectId, n.variantIndex = option.effectId, i
			else build.spec.tree:ProcessStats(n) end
			n.allocMode = node.allocMode or 0
			return n
		end
	end
	return node
end

-- Skills a passive gives that stay on by themselves (a ward, a banner): they count from the moment it's taken. Other skills have to be used,
-- so nothing is claimed for them.
local function standing(skillId)
	local e = data.skills[skillId]
	local t = e and e.skillTypes
	return t and t[SkillType.Persistent] and t[SkillType.OngoingSkill] and t[SkillType.Buff] and not t[SkillType.Meta] and data.gems[data.gemForSkill[e]] or nil
end
-- The skill groups PoB would make for them (in CalcSetup), for passives that aren't really taken.
local function groupsOf(n)
	local out = {}
	for _, s in ipairs(n.modList and n.modList:List(nil, "ExtraSkill") or {}) do
		local gem = standing(s.skillId)
		if gem then
			local g = { label = "", enabled = true, source = "Tree:" .. n.id, sourceNode = n, noSupports = s.noSupports, gemList = { {
				skillId = s.skillId, nameSpec = gem.name, fromTree = true, level = maxGemLevel(gem, build.characterLevel) or 1, quality = 0, enabled = true, count = 1,
				corrupted = false, corruptLevel = 0, enableGlobal1 = true, enableGlobal2 = true, noSupports = s.noSupports,
			} } }
			build.skillsTab:ProcessSocketGroup(g)
			out[#out + 1] = g
		end
	end
	return out
end
local function noSpirit(t, base) return (t.SpiritUnreserved or 0) < 0 and (base.SpiritUnreserved or 0) >= 0 end

-- Hypotheticals, each measured on its own on top of `common`; the loaded character is left unchanged.
-- a = { common = case | nil, cases = { case, ... } }
-- case = { add = {ids}, remove = {ids}, attr = { [id] = "Strength" | "Dexterity" | "Intelligence" | choice }, items = { [slot] = rawText | "" },
--          set = { [id] = 1 | 2 } (passives taken with weapon set points), slots of jewels are called "Jewel <id of the socket>",
--          group = text (replaces the main skill's gems), groups = { [group index] = text } }
-- case.on: the items in it were worn before, so the buffs they come with count as on.
-- a.charmsOn: charms in the cases count as working (PoB otherwise leaves them out until one is switched on).
-- As on PoB's item page, an off-hand that doesn't go with the main hand weapon comes off (a shield next to a two-hander).
-- Returns { base = stats now, results = { stats | false, ... }, errors = { [case] = text }, offHandOff = { [case] = true } }.
local trialId = 1000000 -- item ids far above the ones PoB hands out
function Bridge.evalPlan(a)
	local itemsTab, st, spec = build.itemsTab, build.skillsTab, build.spec
	local calcFunc, baseOut = miscCalc()
	local base = pick(baseOut)
	local flag = build.buildFlag
	local worn, attrs = {}, {} -- items put in place, attribute passives built once per call
	local function item(slotName, raw)
		local it, err = tryItem(raw, "plan " .. slotName, function(text)
			local new, e = newItem(text)
			if not new then return nil, e end
			trialId = trialId + 1
			new.id = trialId
			new:BuildModList()
			return new
		end)
		if not it then error(err) end
		itemsTab.items[it.id], worn[it.id] = it, true
		return it.id
	end
	local function wear(slot, id, undo, on)
		local prev = slot.selItemId
		if slot.nodeId then -- a jewel socket: PoB's own setter rebuilds the whole tree, which the numbers don't need
			local had = spec.jewels[slot.nodeId]
			undo[#undo + 1] = function() slot.selItemId, spec.jewels[slot.nodeId] = prev, had end
			slot.selItemId, spec.jewels[slot.nodeId] = id, id
			return
		end
		swapSkills(slot.slotName, itemsTab.items[prev], itemsTab.items[id], undo, on)
		undo[#undo + 1] = function() slot:SetSelItemId(prev) end
		slot:SetSelItemId(id)
		local it = a.charmsOn and itemsTab.items[id]
		if it and it.type == "Charm" then
			local was = slot.active
			undo[#undo + 1] = function() slot.active = was end
			slot.active = true
		end
	end
	local function apply(case, undo)
		local items, offHandOff = case.items or {}, false
		for slotName, raw in pairs(items) do
			local slot = itemsTab.slots[slotName]
			if not slot then error("no slot " .. tostring(slotName)) end
			wear(slot, raw ~= "" and item(slotName, raw) or 0, undo, case.on)
		end
		if items["Weapon 1"] or items["Weapon 2"] then
			local off = itemsTab.slots["Weapon 2"]
			local it = itemsTab.items[off.selItemId]
			if it and not itemsTab:IsItemValidForSlot(it, "Weapon 2") then
				wear(off, 0, undo)
				offHandOff = true
			end
		end
		local groups = {}
		for i, text in pairs(case.groups or {}) do groups[tonumber(i)] = text end
		if case.group then groups[build.mainSocketGroup] = case.group end
		for i, text in pairs(groups) do
			local old = st.socketGroupList[i]
			if not old then error("no skill group " .. i) end
			local new = regroup(old, text)
			undo[#undo + 1] = function() st.socketGroupList[i] = old end
			st.socketGroupList[i] = new
		end
		return offHandOff
	end
	local function nodes(case, add, remove, undo)
		local attr, sets = case.attr or {}, case.set or {}
		for _, id in ipairs(case.add or {}) do
			local n = spec.nodes[id]
			if n and not spec.allocNodes[id] then
				local which = attr[tostring(id)]
				if (n.isAttribute or n.isMultipleChoiceVariant) and which then
					local key = id .. which
					attrs[key] = attrs[key] or withAttribute(n, which)
					n = attrs[key]
				end
				local set = sets[tostring(id)]
				if set then
					n = copyTableSafe(n, true, true)
					n.allocMode = set
				end
				add[n] = true
			end
		end
		for _, id in ipairs(case.remove or {}) do
			local n = spec.allocNodes[id]
			if n then
				remove[n] = true
				-- (a skill it gives goes with it)
				for i, g in ipairs(st.socketGroupList) do
					if g.sourceNode and g.sourceNode.id == id and g.enabled ~= false and i ~= build.mainSocketGroup then
						undo[#undo + 1] = function() g.enabled = true end
						g.enabled = false
					end
				end
			end
		end
	end
	local function rollback(undo) for j = #undo, 1, -1 do undo[j]() end end

	local out, errors, offHandOff, common = {}, {}, {}, a.common or {}
	-- everything a case changes besides the main skill's gems, for Army.full
	local army = build.calcsTab.mainOutput.Army
	local function restOf(case)
		if not army then return nil end
		local k = { build.outputRevision, tostring(a.charmsOn), tostring(case.on) }
		for _, f in ipairs({ "add", "remove", "attr", "set", "items", "groups" }) do
			local m, l = {}, {}
			for _, src in ipairs({ common, case }) do
				for x, v in pairs(src[f] or {}) do if type(x) == "number" then m[tostring(v)] = "" else m[x] = tostring(v) end end
			end
			if f == "groups" then m[tostring(build.mainSocketGroup)] = nil end
			for x, v in pairs(m) do l[#l + 1] = x .. "=" .. v end
			table.sort(l)
			k[#k + 1] = table.concat(l, ";")
		end
		return table.concat(k, "|")
	end
	local cundo = {}
	local ok, err = pcall(apply, common, cundo)
	if ok then
		for i, case in ipairs(a.cases or {}) do
			local undo = {}
			local ok2, res = pcall(function()
				if apply(case, undo) then offHandOff[tostring(i)] = true end
				local add, remove = {}, {}
				nodes(common, add, remove, undo)
				nodes(case, add, remove, undo)
				local list, own = st.socketGroupList, #st.socketGroupList
				undo[#undo + 1] = function() for k = #list, own + 1, -1 do list[k] = nil end end
				for n in pairs(add) do
					if n.ascendancyName then for _, g in ipairs(groupsOf(n)) do list[#list + 1] = g end end
				end
				local override = { addNodes = next(add) and add or nil, removeNodes = next(remove) and remove or nil }
				Army.rest = restOf(case)
				local res = calcFunc(override)
				local t = pick(res)
				local buffs = #list > own
				for k = 1, own do buffs = buffs or list[k].needsSpirit end
				if buffs and noSpirit(t, base) then -- not enough to have it on
					for k = #list, own + 1, -1 do list[k] = nil end
					for _, g in ipairs(list) do if g.needsSpirit then g.enabled = false end end
					res = calcFunc(override)
					t = pick(res)
				end
				for slotName in pairs(MAIN) do
					local it = itemsTab.items[itemsTab.slots[slotName].selItemId]
					if it and worn[it.id] then checkWearable(t, res, slotName, it) end
				end
				return t
			end)
			Army.rest = nil
			rollback(undo)
			out[i] = ok2 and res or false
			if not ok2 then errors[tostring(i)] = tostring(res) end
		end
	end
	rollback(cundo)
	for id in pairs(worn) do itemsTab.items[id] = nil end
	build.buildFlag = flag
	if not ok then error(err) end
	return { base = base, results = out, errors = next(errors) and errors or nil, offHandOff = next(offHandOff) and offHandOff or nil }
end

-- The charms you wear, and how many slots there are for them.
function Bridge.charms()
	local tab, worn = build.itemsTab, {}
	for i = 1, 6 do
		local slot = tab.slots["Charm " .. i]
		local it = slot and tab.items[slot.selItemId]
		if it then worn[#worn + 1] = { base = it.baseName, raw = it:BuildRaw() } end
	end
	return { worn = worn, limit = build.calcsTab.mainOutput.CharmLimit or 0 }
end

-- Really makes the change that evalPlan only tries (same `case`): the tree, the gear and the gems are changed and everything is
-- calculated from scratch. A second opinion for the self-test. The character that was loaded is gone afterwards.
-- Skills that new passives give are off as in evalPlan, unless they stay on by themselves.
function Bridge.applyPlan(case)
	local spec, st = build.spec, build.skillsTab
	for _, id in ipairs(case.remove or {}) do
		local n = spec.allocNodes[id]
		if n then spec:DeallocSingleNode(n) end
	end
	for _, id in ipairs(case.add or {}) do
		local n, which = spec.nodes[id], (case.attr or {})[tostring(id)]
		for i, option in ipairs(which and spec.tree.nodes[id].options or {}) do
			if option.dn ~= which then
			elseif n.isMultipleChoiceVariant then spec:SwitchVariantNode(id, option.effectId)
			else spec:SwitchAttributeNode(id, i) end
		end
		n.alloc, n.allocMode = true, (case.set or {})[tostring(id)] or 0
		spec.allocNodes[id] = n
	end
	spec:BuildAllDependsAndPaths()
	for i, text in pairs(case.groups or {}) do st.socketGroupList[tonumber(i)] = regroup(st.socketGroupList[tonumber(i)], text) end
	local items = {}
	for slotName, raw in pairs(case.items or {}) do
		local slot = build.itemsTab.slots[slotName]
		if slot.nodeId and raw ~= "" then
			local item = newItem(raw)
			build.itemsTab:AddItem(item, true)
			slot:SetSelItemId(item.id)
		elseif raw ~= "" then items[slotName] = raw else build.itemsTab.slots[slotName]:SetSelItemId(0) end
	end
	local had = {}
	for _, g in ipairs(st.socketGroupList) do
		had[g] = true
		if g.source and g.gemList[1] and g.gemList[1].skillId then had[g.gemList[1].skillId] = g end
	end
	Army.carryingOut = true
	local ok, res = pcall(function()
		local errors, given = Bridge.equip({ items = items }).errors, {}
		for _, g in ipairs(st.socketGroupList) do
			local id = g.gemList[1] and g.gemList[1].skillId
			local e = id and data.skills[id]
			local before = e and had[id]
			if had[g] or not g.source or not e then
			elseif g.source:match("^Tree:") then
				if standing(id) then given[#given + 1] = g else g.enabled = false end
			elseif before then g.armyPart, g.armyDps, g.armyFit = before.armyPart, before.armyDps, before.armyFit
			elseif g.groupCount and build.calcsTab.mainOutput.Army then g.armyPart = true
			-- a buff that comes with a new item isn't in evalPlan's numbers: you turn it on yourself, if you have the spirit
			elseif e.skillTypes[SkillType.HasReservation] then g.enabled = false end
		end
		recalc()
		if #given > 0 and noSpirit(pick(build.calcsTab.mainOutput), {}) then
			for _, g in ipairs(given) do g.enabled = false end
			recalc()
		end
		local now = Bridge.state()
		now.errors = errors
		return now
	end)
	Army.carryingOut = false
	if not ok then error(res, 0) end
	return res
end

-- The part of the passive tree the character can reach within `maxDist` points, plus what is allocated (for connectivity).
-- Left out: ascendancy passives, campaign reward passives, passives whose unlock condition isn't met.
function Bridge.treeReach(a)
	local spec, maxDist = build.spec, a.maxDist or 8
	local function usable(n)
		if n.ascendancyName or n.type == "OnlyImage" or n.type == "Mastery" or n.type == "AscendClassStart" then return false end
		if n.alloc then return true end
		return not n.isQuestReward and n.type ~= "ClassStart" and n.path and n.pathDist and n.pathDist > 0 and n.pathDist <= maxDist
			and not n.isOnlyWeaponSet and not n.isMultipleChoiceOption
	end
	local out = {}
	for id, n in pairs(spec.nodes) do
		if usable(n) then
			local links, sd = {}, {}
			for _, o in ipairs(n.linked or {}) do if usable(o) then links[#links + 1] = o.id end end
			for _, l in ipairs(n.sd or {}) do sd[#sd + 1] = l end
			out[#out + 1] = {
				id = id, name = n.dn, type = n.type, links = links, sd = sd, attr = n.isAttribute and true or false, alloc = n.alloc and true or false,
				free = (n.isQuestReward or n.isFreeAllocate) and true or false, set = n.allocMode or 0,
				dist = n.pathDist or 0, partial = (n.unknown or n.extra) and true or false,
			}
		end
	end
	return { nodes = out }
end

-- What the plan needs to know beyond the ordinary passives (brain_more.rs):
-- ascendancies = { { name, own, nodes = { { id, name, type, links, sd, alloc, cost, partial, choices, pick, needs } } } }: the character's, or without
--   one all of its class. `choices` = what a passive with several choices offers; `pick` = one of the passives of which only one can be
--   taken together with the passive before it.
-- set = weapon set of the main skill, sets = passives taken in set 1 and 2, sockets = the jewel sockets the character has.
function Bridge.coverInfo()
	local spec = build.spec
	local function text(sd)
		local t = {}
		for _, l in ipairs(sd or {}) do t[#t + 1] = l end
		return t
	end
	-- (a skill that has to be used isn't counted either)
	local function partial(n)
		for _, s in ipairs(n.modList and n.modList:List(nil, "ExtraSkill") or {}) do if not standing(s.skillId) then return true end end
		return (n.unknown or n.extra) and true or false
	end
	local out = { ascendancies = {}, sockets = {} }
	local own = spec.curAscendClassId ~= 0
	for i, asc in pairs(spec.curClass.classes or {}) do
		local start = asc.startNodeId and spec.nodes[asc.startNodeId]
		if start and i ~= 0 and (not own or i == spec.curAscendClassId) then
			local list = {}
			for id, n in pairs(spec.nodes) do
				local hidden = n.variantRequirement and not (n.variantRequirement.effectId and spec:IsNodeVariantVisible(n))
				if n.ascendancyName == start.ascendancyName and n.type ~= "OnlyImage" and not hidden and not n.isOnlyWeaponSet then
					local links, choices = {}, nil
					for _, o in ipairs(n.linked or {}) do links[#links + 1] = o.id end
					local tn = spec.tree.nodes[id] or n
					if n.isMultipleChoiceVariant then
						choices = {}
						for k, o in ipairs(tn.options or {}) do choices[k] = { name = o.dn, sd = text(o.sd), partial = partial(o) } end
					end
					list[#list + 1] = {
						id = id, name = n.dn, type = n.type, links = links, sd = text(choices and tn.stats or n.sd), alloc = n.alloc and true or false,
						cost = (n.isMultipleChoiceOption or n.isFreeAllocate) and 0 or 1, partial = not choices and partial(n), choices = choices,
						pick = n.isMultipleChoiceOption and true or false, needs = n.unlockConstraint and n.unlockConstraint.nodes or nil,
					}
				end
			end
			table.sort(list, function(x, y) return x.id < y.id end)
			out.ascendancies[#out.ascendancies + 1] = { name = asc.name, own = own, nodes = list }
		end
	end
	table.sort(out.ascendancies, function(x, y) return x.name < y.name end)
	local _, _, _, _, one, two = spec:CountAllocNodes()
	out.sets = { one, two }
	out.set = build.skillsTab:GetSocketGroupWeaponSet(build.skillsTab.socketGroupList[build.mainSocketGroup])
	for name, slot in pairs(build.itemsTab.slots) do
		if slot.nodeId and spec.allocNodes[slot.nodeId] then
			local item = build.itemsTab.items[slot.selItemId]
			local n = spec.nodes[slot.nodeId]
			out.sockets[#out.sockets + 1] = {
				id = slot.nodeId, item = itemSummary(item), raw = item and item:BuildRaw() or nil,
				-- some sockets take only some jewels
				special = (n.sinister or n.containJewelSocket or n.charmSocket) and true or false,
			}
		end
	end
	table.sort(out.sockets, function(x, y) return x.id < y.id end)
	return out
end

-- What a jewel can have: { lines, prefix, group, on = { "Ruby", … } }. Not the ones that change passives around them.
local jewelMods
function Bridge.jewelPool()
	if jewelMods then return { mods = jewelMods } end
	jewelMods = {}
	local bases = { { "Ruby", "strjewel" }, { "Emerald", "dexjewel" }, { "Sapphire", "intjewel" } }
	for id, m in pairs(LoadModule("Data/ModJewel")) do
		local on, x = {}, {}
		for _, b in ipairs(bases) do
			for i, key in ipairs(m.weightKey or {}) do
				if key == b[2] or key == "jewel" or key == "default" then -- the first that fits decides
					if (m.weightVal[i] or 0) > 0 then on[#on + 1] = b[1] end
					break
				end
			end
		end
		for _, l in ipairs(m) do if type(l) == "string" then x[#x + 1] = l end end
		if #on > 0 and #x > 0 and (m.type == "Prefix" or m.type == "Suffix") then
			jewelMods[#jewelMods + 1] = { id = id, lines = x, prefix = m.type == "Prefix", group = m.group or id, on = on }
		end
	end
	table.sort(jewelMods, function(x, y) return x.id < y.id end)
	return { mods = jewelMods }
end

-- Supports the main skill (or group a.group) can use, with what they say and what PoB can't calculate about them.
-- `tier` is the uncut support gem level they are cut from (0 = not cut from uncut gems: old or drop-only).
function Bridge.supportCandidates(a)
	local group = build.skillsTab.socketGroupList[a.group or build.mainSocketGroup]
	local active
	for _, s in ipairs(build.calcsTab.mainEnv.player.activeSkillList) do
		if s.socketGroup == group and not (s.activeEffect.srcInstance and s.activeEffect.srcInstance.fromItem) then active = s; break end
	end
	active = active or build.calcsTab.mainEnv.player.mainSkill
	local ATTR = { "Str", "Dex", "Int" }
	local out = {}
	for _, g in pairs(data.gems) do
		local ge = g.grantedEffect
		if ge.support and not ge.fromItem and not ge.fromTree and not ge.legacy and not ge.hidden and calcLib.canGrantedEffectSupportActiveSkill(ge, active) then
			local lv = ge.levels[1] or {}
			local lines, unknown = {}, {}
			for _, set in ipairs(ge.statSets or {}) do
				pcall(function()
					local stats = calcLib.buildSkillInstanceStats({ level = 1, quality = 0 }, ge, set)
					local text, map = data.describeStats(stats, set.statDescriptionScope)
					for _, l in ipairs(text) do
						local stat = map[l]
						lines[#lines + 1] = stripColor(l)
						if stat and not ((set.statMap and set.statMap[stat]) or data.skillStatMap[stat]) then unknown[#unknown + 1] = stripColor(l) end
					end
				end)
			end
			local fam = {}
			for _, f in ipairs(ge.gemFamily or {}) do fam[#fam + 1] = f end
			out[#out + 1] = {
				name = g.name, tier = g.Tier or 0, lineage = ge.isLineage and true or false, attr = ATTR[ge.color or 0], family = fam,
				reqLevel = lv.levelRequirement or 0, cost = lv.manaMultiplier or 0, spirit = lv.spiritReservationFlat or 0,
				text = stripColor(ge.description), lines = lines, unknown = unknown,
			}
		end
	end
	table.sort(out, function(x, y) return x.name < y.name end)
	return { skill = active.activeEffect.grantedEffect.name, supports = out }
end

-- Is what this file leaves out really without effect? The loaded character calculated by PoB's untouched code, compared
-- with every shorter way used here. Returns the stats that differ (none, unless a new PoB version changed something).
function Bridge.selfCheck()
	local short = quick()
	recalc()
	local ways = { quick = short, full = pick(build.calcsTab.mainOutput), after = quick() }
	plain = true
	local ok, err = pcall(recalc)
	local want = pick(build.calcsTab.mainOutput)
	plain = false
	recalc()
	if not ok then error(err, 0) end
	local differ, n = {}, 0
	for _, k in ipairs(OUT_KEYS) do
		if want[k] then n = n + 1 end
		for way, got in pairs(ways) do
			if want[k] ~= got[k] then differ[#differ + 1] = { stat = k, way = way, want = want[k], got = got[k] } end
		end
	end
	return { stats = n, differ = differ }
end

-- These calculate for themselves and need nothing from the last full calculation.
local MEASURES = { scenarios = true, probeStats = true, evalGroups = true }
-- These put another build (or other gear) in place.
local REPLACES = { load = true, configure = true, equip = true, applyPlan = true, importBuildFile = true, newBuild = true }

-- Entry point used by the host: Bridge.call(name, jsonArgs) -> json
function Bridge.call(name, json)
	local args = dkjson.decode(json) or {}
	local fn = Bridge[name]
	if not fn then return dkjson.encode({ ok = false, error = "unknown function " .. tostring(name) }) end
	quietUI()
	if stale and not MEASURES[name] and not REPLACES[name] then recalc() end
	if REPLACES[name] then loaded = nil end
	local ok, res = pcall(fn, args)
	if not ok then return dkjson.encode({ ok = false, error = tostring(res) }) end
	return dkjson.encode({ ok = true, result = res })
end

-- A plan runs hundreds of PoB's very long calculations: with the small limits PoB sets, the compiled code was thrown away several
-- times in each and most of the long functions were never compiled.
jit.opt.start("maxtrace=60000", "maxmcode=131072", "maxside=1000", "maxsnap=2000", "maxrecord=16000")

-- Memory may double before a cleanup interrupts a calculation (PoB: quadruple); the host also cleans up while idle.
collectgarbage("setpause", 220)
return "bridge ready"
