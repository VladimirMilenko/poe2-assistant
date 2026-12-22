-- How many minions a character has, and what they deal together. PoB calculates one minion and leaves the number to the user.
-- Loaded before bridge.lua, which calls count() after every calculation and full() around PoB's sum over several skills.
--   reserved one by one (skeletons, spectres): the number on the gem, or one and as many more as the spirit left over pays for
--   with a limit (zombies, raging spirits, wolf packs): the limit, or fewer when they run out sooner than you can make them
--   everything else (companions, djinns): one
-- The account doesn't say how many you summoned, and neither does a PoB file where every number is still 1: then it's assumed.
Army = { solo = false } -- solo: only the main skill counts

local floor, max, min = math.floor, math.max, math.min
local last     -- what count() found in the last calculation
local summing = false -- inside PoB's sum over several skills

local function summons(skill)
	local m = skill.minion
	return m and m.minionData and not m.hostile and skill.socketGroup and skill.socketGroup.enabled ~= false and true or false
end
local function frees(skill) return skill.skillModList:Sum("BASE", skill.skillCfg, "MinionFreeSpiritCount") end
local function written(skill)
	local g = skill.socketGroup
	if g.groupCount then return g.groupCount end
	local src = skill.activeEffect.srcInstance
	return src and tonumber(src.count) or 1
end

-- Spirit that one more of them reserves, worked out as PoB does (calcs.doActorLifeManaSpiritReservation).
local function spiritEach(skill)
	local list, cfg = skill.skillModList, skill.skillCfg
	if list:Sum("BASE", cfg, "LifeReservePercentPerSpirit") > 0 then return 0 end -- paid with life
	local base = (skill.skillData.spiritReservationFlat or skill.activeEffect.grantedEffectLevel.spiritReservationFlat or 0) + list:Sum("BASE", cfg, "ExtraSpirit")
	base = base * floor(list:More(cfg, "ReservationMultiplier") * 10000 + 1e-6) / 10000
	local more, inc = list:More(cfg, "SpiritReserved", "Reserved"), list:Sum("INC", cfg, "SpiritReserved", "Reserved")
	if base == 0 or more <= 0 or inc <= -100 then return 0 end
	local eff = max(list:Sum("INC", cfg, "SpiritReservationEfficiency", "ReservationEfficiency"), -100)
	return max(floor(base * (100 + inc) / 100 * more / (1 + eff / 100) / list:More(cfg, "SpiritReservationEfficiency", "ReservationEfficiency") + 0.5), 0)
end

local PACKS = { "skill_wolf_pack_size", "ravenous_swarm_maximum_swarm_count" } -- (PoB has no modifier for these)
local function limitOf(env, skill)
	local list, cfg, name = skill.skillModList, skill.skillCfg, skill.minion.minionData.limit
	local n = name and (env.modDB:Override(nil, name) or calcLib.val(list, name, cfg)) or 0
	if n == 0 then
		local e = skill.activeEffect
		local ok, stats = pcall(calcLib.buildSkillInstanceStats, { level = e.level, quality = e.quality or 0 }, e.grantedEffect, e.grantedEffect.statSets[1])
		for _, k in ipairs(ok and PACKS or {}) do n = max(n, stats[k] or 0) end
	end
	return n > 0 and floor(n + calcLib.val(list, "ActiveMinionLimit", cfg)) or 0
end
-- Minions that run out: how many are up while you keep making them, one use after another.
local function kept(skill)
	local t, data, list, cfg = skill.skillTypes, skill.skillData, skill.skillModList, skill.skillCfg
	if t[SkillType.HasReservation] or not data.duration then return math.huge end
	local each = max(skill.activeEffect.grantedEffect.castTime or 0, (data.cooldown or 0) / max(calcLib.mod(list, cfg, "CooldownRecovery"), 0.01))
	if each <= 0 then return math.huge end
	return max(floor(data.duration * calcLib.mod(list, cfg, "Duration") / each) * max(calcLib.val(list, "MinionPerCastCount", cfg), 1), 1)
end

-- Uses a second it takes to keep `count` of them up. 0: they stay until they die.
local function upkeep(skill, count)
	local data, list, cfg = skill.skillData, skill.skillModList, skill.skillCfg
	if skill.skillTypes[SkillType.HasReservation] or not data.duration then return 0 end
	local lasts = data.duration * calcLib.mod(list, cfg, "Duration") * max(calcLib.val(list, "MinionPerCastCount", cfg), 1)
	return lasts > 0 and count / lasts or 0
end

-- Made from corpses: with none around, as against a boss, only a skill you play with is worth counting.
local function corpses(skill) return skill.skillTypes[SkillType.TargetsDestructibleCorpses] and true or false end
local function onBoss()
	local b = build.configTab.input.enemyIsBoss
	return b ~= nil and b ~= "None"
end

-- A skill that came with an item goes with it. (In a hypothetical, PoB keeps the skill groups as they are.)
local function gone(env, skill)
	local g = skill.socketGroup
	if not g.sourceItem or not g.slot then return false end
	local worn = env.player.itemList[g.slot]
	if worn == g.sourceItem then return false end
	for _, s in ipairs(worn and worn.grantedSkills or {}) do
		if s.skillId == skill.activeEffect.grantedEffect.id then return false end
	end
	return true
end

-- After a calculation: the number of each minion that counts, on output.Army. Nothing when the main skill has no minions.
function Army.count(env)
	if summing then
		local skill, m = env.player.mainSkill, env.minion
		local row = last and skill and last.by[skill.socketGroup]
		if row and m and m.output then row.dps = m.output.CombinedDPS or 0 end
		return
	end
	last = nil
	local main, out = env.player.mainSkill, env.player.output
	if not main or not summons(main) then return end
	local a = { rows = {}, by = {}, known = false }
	local fill
	for _, s in ipairs(env.player.activeSkillList) do
		local g = s.socketGroup
		if summons(s) and not a.by[g] and (s == main or not gone(env, s)) and (s == main or (g ~= main.socketGroup and not Army.solo and (g.armyPart and not (corpses(s) and onBoss()) or g.includeInFullDPS))) then
			local many = s.skillTypes[SkillType.MultipleReservation] and true or false
			local row = { skill = s, name = s.minion.minionData.name, main = s == main, count = written(s), many = many }
			if many then
				row.least = max(frees(s), 1)
				row.count = max(row.count, row.least)
				a.known = a.known or row.count > row.least
				-- the spirit left over goes to the main skill's, or else to the ones that do the most. Not to the free ones a sceptre brings:
				-- whether you want more of those is anyone's guess.
				if s == main or row.least == 1 and not (fill and (fill.main or (fill.skill.socketGroup.armyDps or 0) >= (g.armyDps or 0))) then fill = row end
			else
				local limit = limitOf(env, s)
				if row.count <= 1 and limit > 0 then
					row.count = min(limit, kept(s))
					row.limit, row.corpses = limit, corpses(s)
				end
			end
			a.rows[#a.rows + 1], a.by[g] = row, row
			if s == main then a.main = row end
		end
	end
	local spirit = out.SpiritUnreserved or 0
	local each = fill and spiritEach(fill.skill) or 0
	if each > 0 then
		local fit = floor(spirit / each)
		a.room, a.fill = spirit / each - fit, fill
		if a.known then -- the numbers in the file hold for the character as it is; a change adds or costs some
			local g = fill.skill.socketGroup
			g.armyFit = g.armyFit or fit
			fit = fit - g.armyFit
		end
		local n = max(fill.count + fit, fill.least)
		spirit = spirit - (n - fill.count) * each
		fill.count = n
	end
	a.spirit = spirit
	a.out, a.set = out, env.weaponSet
	out.Army, last = a, a
end

-- How many of a skill PoB's own sum should count, when the file marks skills for it.
function Army.times(skill)
	local row = summing and last and last.by[skill.socketGroup]
	return row and row.skill.activeEffect.grantedEffect == skill.activeEffect.grantedEffect and row.count or nil
end

-- What minions deal together, added up as PoB does (calcs.calcFullDPS): hits add up, of an ailment only the strongest counts.
local STRONGEST = { "BleedDPS", "IgniteDPS", "BurningGroundDPS", "PoisonDPS", "CausticGroundDPS" }
local function together(parts)
	local sum, best, cull = 0, {}, 1
	for _, p in ipairs(parts) do
		local o = p.out
		sum = sum + ((o.TotalDPS or 0) + (o.ImpaleDPS or 0)) * p.count + (o.DecayDPS or 0) + (o.TotalDot or 0)
		for _, k in ipairs(STRONGEST) do best[k] = max(best[k] or 0, o[k] or 0) end
		cull = max(cull, o.CullMultiplier or 1)
	end
	for _, v in pairs(best) do sum = sum + v end
	return sum * cull
end
local function parts(row, player, minion) return { out = minion, count = row.count }, { out = player, count = 1 } end

-- While supports for the main skill are tried, the other minions stay as they are: their last numbers, and everything else about
-- the character they were calculated with (evalPlan says what that is in Army.rest). Not used when the main skill puts something
-- on allies or enemies.
local others, othersFor = nil, nil
local function alone(skill)
	if skill.buffList[1] then return false end
	for _, s in ipairs(skill.minion and skill.minion.activeSkillList or {}) do if s.buffList[1] then return false end end
	return true
end

local AGAIN = { nodeAlloc = true, requirementsItems = true, requirementsGems = true, skills = true, everything = true }
-- In place of PoB's sum over several skills (Full DPS): the minions that fight together. PoB's own way calculates the main
-- skill twice. `sum` is PoB's, for files that mark skills for it. nil: nothing to add up.
function Army.full(calcs, marked, sum, mode, override, spec)
	if marked then
		summing = true
		local ok, res = pcall(sum)
		summing = false
		if not ok then error(res, 0) end
		return res
	end
	local a = last
	if not a then return nil end
	-- One kind alone: no sum, but PoB's calculator for hypotheticals has to keep asking. An item may bring a second kind.
	if #a.rows < 2 then return { combinedDPS = 0, TotalDotDPS = 0, skills = { { name = "Minions", dps = 0, count = 1 } } } end
	local all = { parts(a.main, a.out, a.out.Minion) }
	local rest = Army.rest and alone(a.main.skill) and Army.rest
	local known, keep = rest and othersFor == rest and others, rest and {}
	for _, row in ipairs(known and a.rows or {}) do
		local k = not row.main and known[row.skill.socketGroup]
		if k then
			row.dps = k.dps
			all[#all + 1], all[#all + 2] = parts(row, k.player, k.minion)
		elseif not row.main then known = nil break end
	end
	if rest and not known then all = { parts(a.main, a.out, a.out.Minion) } end
	summing = true
	local ok, err = pcall(function()
		local db = { cachedPlayerDB = spec.cachedPlayerDB, cachedEnemyDB = spec.cachedEnemyDB, cachedMinionDB = spec.cachedMinionDB }
		local env, skills
		for _, row in ipairs(known and {} or a.rows) do
			if not row.main then
				local g, use = row.skill.socketGroup, nil
				if g.usingSkillSet and a.set and g.usingSkillSet ~= a.set then -- from the other weapon set
					local o = copyTable(override or {}, true)
					o.weaponSet, o.mainSocketGroup = g.usingSkillSet, isValueInArray(build.skillsTab.socketGroupList, g)
					use = calcs.initEnv(build, mode, o)
				elseif env then
					db.env, db.accelerate = env, AGAIN
					use = calcs.initEnv(build, mode, override, db)
				else
					env = calcs.initEnv(build, mode, override, db)
					skills, use = env.player.activeSkillList, env
				end
				for _, s in ipairs(use == env and skills or use.player.activeSkillList) do
					if s.socketGroup == g and s.activeEffect.grantedEffect == row.skill.activeEffect.grantedEffect then
						use.triggerSourceCache = {}
						use.player.mainSkill = s
						calcs.perform(use, true)
						local x, y = parts(row, copyTable(use.player.output, true), copyTable(use.minion and use.minion.output or {}, true))
						all[#all + 1], all[#all + 2] = x, y
						if keep then keep[g] = { player = y.out, minion = x.out, dps = row.dps } end
						break
					end
				end
			end
		end
	end)
	summing = false
	if not ok then error(err, 0) end
	if keep and not known then others, othersFor = keep, rest end
	local total = together(all)
	return { combinedDPS = total, TotalDotDPS = 0, skills = { { name = "Minions", dps = total, count = 1 } } }
end

-- The character itself is about to be calculated: the numbers in the file hold for it. Not so while a change is carried out
-- (Army.carryingOut): that has to come out as it was measured.
function Army.fresh()
	others, othersFor = nil, nil
	for _, g in ipairs(Army.carryingOut and {} or build.skillsTab.socketGroupList) do g.armyFit = nil end
end

-- Which other minion skills fight along: the ones with a real share of the damage. Returns true when that changed and the
-- numbers have to be calculated again. `calc` calculates everything.
local chosenFor, chosenBuild
function Army.choose(calc)
	if Army.carryingOut then return end
	local groups, sig = build.skillsTab.socketGroupList, { tostring(build.mainSocketGroup), tostring(build.characterLevel) }
	for i, g in ipairs(groups) do
		sig[#sig + 1] = i .. (g.enabled == false and "-" or "+")
		for _, gi in ipairs(g.gemList or {}) do sig[#sig + 1] = tostring(gi.nameSpec) .. tostring(gi.level) .. tostring(gi.enabled) .. tostring(gi.count) end
	end
	sig = table.concat(sig, "|")
	if chosenBuild == build.skillsTab and chosenFor == sig then return end
	chosenBuild, chosenFor = build.skillsTab, sig
	local marked = false
	for _, g in ipairs(groups) do g.armyPart, g.armyDps = nil, nil; marked = marked or g.includeInFullDPS end
	local main = build.calcsTab.mainEnv and build.calcsTab.mainEnv.player.mainSkill
	if marked or not main or not summons(main) then return end
	local first, others = {}, 0
	for _, s in ipairs(build.calcsTab.mainEnv.player.activeSkillList) do
		local g = s.socketGroup
		if g and not first[g] then
			first[g] = s
			if g ~= main.socketGroup and summons(s) then g.armyPart, others = true, others + 1 end
		end
	end
	if others == 0 then return end
	calc()
	local rows, total = {}, 0
	for g, row in pairs(last and last.by or {}) do
		g.armyDps = (row.dps or 0) * row.count
		total = total + g.armyDps
		if not row.main then rows[#rows + 1] = g end
	end
	table.sort(rows, function(x, y) return x.armyDps > y.armyDps end)
	for i, g in ipairs(rows) do g.armyPart = (i <= 2 and g.armyDps >= 0.1 * total) or nil end
	return true
end

-- The stats bridge.lua reports, with the whole army's damage in place of one minion's. `own`: what the player deals with the skill.
function Army.apply(t, out)
	local a, m = out.Army, out.Minion
	if not a or not m or type(m.CombinedDPS) ~= "number" then return end
	local own, n = t.CombinedDPS or 0, a.main.count
	if m.CombinedDPS * n <= own then return end
	t.TotalDPS = (m.TotalDPS or 0) * n + (t.TotalDPS or 0)
	t.TotalDot = (m.TotalDot or 0) + (t.TotalDot or 0)
	local many = #a.rows > 1 and (t.FullDPS or 0) > 0
	t.CombinedDPS = many and t.FullDPS or together({ parts(a.main, out, m) })
	local all = 0
	for _, r in ipairs(a.rows) do all = all + r.count end
	t.MinionDPS, t.MinionCount = m.CombinedDPS, all -- one of the main skill's, and how many there are of all kinds
	-- the spirit left over is part of the next one's price: that part of what the next one would add to the damage
	local total = many and t.FullDPS or t.CombinedDPS
	if a.room and total > 0 then t.MinionRoom = a.room * (a.fill.main and m.TotalDPS or a.fill.dps or 0) / total end
	t.MinionCasts = upkeep(a.main.skill, n)
	t.MinionLife = type(m.Life) == "number" and m.Life or nil
	-- hits of an average enemy that one of them survives (they come back on their own, short-lived ones are made again)
	local function hits(o) return type(o.TotalNumberOfHits) == "number" and o.TotalNumberOfHits < 1e6 and o.TotalNumberOfHits or nil end
	t.MinionHits, t.HitsYouSurvive = hits(m), hits(out)
	if a.spirit and t.SpiritUnreserved then t.SpiritUnreserved = a.spirit end
end

-- The army in words' worth of data: { name, count, each (damage), why = "spirit" | "few" | "limit" | "one" | "written",
-- spirit (one more takes), limit, main, corpses, group (index of the skill group) }
function Army.report(out)
	local a, m, res = out and out.Army, out and out.Minion, {}
	for _, r in ipairs(a and m and a.rows or {}) do
		res[#res + 1] = {
			name = r.name, count = r.count, each = r.main and m.CombinedDPS or r.dps or 0, main = r.main,
			why = r.many and (a.known and "written" or r == a.fill and "spirit" or "few") or r.limit and "limit" or r.count > 1 and "written" or "one",
			group = isValueInArray(build.skillsTab.socketGroupList, r.skill.socketGroup), spirit = r.many and spiritEach(r.skill) or nil, limit = r.limit, corpses = r.corpses,
		}
	end
	return res[1] and res or nil
end
