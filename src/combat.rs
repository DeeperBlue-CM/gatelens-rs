//! Local deterministic experiment, not a verified Guild Wars damage/rules engine.
#![forbid(unsafe_code)]
use std::fmt;

pub const MAX_ACTORS: usize = 4;
pub const MAX_SKILLS: usize = 2;
pub const MAX_VITAL: u32 = 1_000_000;
pub const MAX_EVENTS: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Actor {
    pub health: u32, pub max_health: u32,
    pub energy: u32, pub max_energy: u32,
    pub team: u8,
}
impl Actor { pub fn alive(self) -> bool { self.health != 0 } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect { Damage(u32), Heal(u32) }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetRule { Ally, Foe, AnyAlive }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provenance { OrisonRank12Candidate, Synthetic, Custom }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Skill {
    pub energy_cost: u32, pub activation_ms: u64, pub recharge_ms: u64,
    pub effect: Effect, pub target_rule: TargetRule, pub provenance: Provenance,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    AdvanceTo(u64), Use { skill: usize, target: usize }, Interrupt,
    Damage { target: usize, amount: u32 }, Heal { target: usize, amount: u32 },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure { TargetDead }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    TimeAdvanced,
    EnergySpent { actor: usize, amount: u32, remaining: u32 },
    ActivationStarted { skill: usize, target: usize, finish_ms: u64 },
    ActivationCompleted { skill: usize, target: usize },
    ActivationInterrupted { skill: usize },
    ActivationFailed { skill: usize, reason: Failure },
    ActivationStoppedByDeath { skill: usize },
    RechargeStarted { skill: usize, ready_ms: u64 },
    DamageApplied { target: usize, requested: u32, actual: u32, remaining: u32 },
    HealApplied { target: usize, requested: u32, actual: u32, remaining: u32 },
    Died { actor: usize },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event { pub seq: u64, pub time_ms: u64, pub kind: EventKind }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    ActorCount, SkillCount, InvalidActor, InvalidSkill, InvalidConfig,
    CasterDead, TargetDead, WrongTargetTeam, Busy, Recharging, NotEnoughEnergy,
    NoActivation, TimeRegression, TimeOverflow, AmountLimit, EventLimit, Allocation,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f,"{self:?}") }
}
impl std::error::Error for Error {}
type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending { pub skill: usize, pub target: usize, pub finish_ms: u64 }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub now_ms: u64, pub actors: [Actor; MAX_ACTORS], pub actor_count: usize,
    pub ready_ms: [u64; MAX_SKILLS], pub pending: Option<Pending>,
}
#[derive(Clone, Debug)]
pub struct Engine {
    state: State,
    skills: [Option<Skill>; MAX_SKILLS],
    events: Vec<Event>,
}
impl Engine {
    pub fn new(actors: &[Actor], skills: &[Skill]) -> Result<Self> {
        if actors.is_empty() || actors.len()>MAX_ACTORS { return Err(Error::ActorCount); }
        if skills.is_empty() || skills.len()>MAX_SKILLS { return Err(Error::SkillCount); }
        for actor in actors {
            if actor.max_health==0 || actor.max_health>MAX_VITAL ||
                actor.max_energy>MAX_VITAL || actor.health>actor.max_health ||
                actor.energy>actor.max_energy || (!actor.alive() && actor.energy!=0) {
                return Err(Error::InvalidConfig);
            }
        }
        for skill in skills {
            let amount=match skill.effect { Effect::Damage(n)|Effect::Heal(n)=>n };
            if skill.energy_cost>MAX_VITAL || amount>MAX_VITAL {
                return Err(Error::InvalidConfig);
            }
        }
        let dummy=Actor{health:0,max_health:0,energy:0,max_energy:0,team:0};
        let mut actor_array=[dummy;MAX_ACTORS]; actor_array[..actors.len()].copy_from_slice(actors);
        let mut skill_array=[None;MAX_SKILLS];
        for (slot,skill) in skills.iter().enumerate() { skill_array[slot]=Some(*skill); }
        Ok(Self { state:State{now_ms:0,actors:actor_array,actor_count:actors.len(),
            ready_ms:[0;MAX_SKILLS],pending:None},skills:skill_array,events:Vec::new() })
    }
    pub fn state(&self) -> State { self.state }
    pub fn events(&self) -> &[Event] { &self.events }
    pub fn skill(&self, slot: usize) -> Option<Skill> { self.skills.get(slot).copied().flatten() }
    /// Rejection changes neither time, resources, pending action nor event journal.
    /// Host must advance explicitly. Scheduled completion wins at its exact timestamp.
    pub fn apply(&mut self, command: Command) -> Result<&[Event]> {
        let mut next=self.state;
        let mut staged=Vec::new();
        staged.try_reserve(8).map_err(|_|Error::Allocation)?;
        self.plan(&mut next,command,&mut staged)?;
        let count=self.events.len().checked_add(staged.len()).ok_or(Error::EventLimit)?;
        if count>MAX_EVENTS { return Err(Error::EventLimit); }
        self.events.try_reserve(staged.len()).map_err(|_|Error::Allocation)?;
        let start=self.events.len();
        for (time_ms,kind) in staged {
            self.events.push(Event{seq:self.events.len() as u64+1,time_ms,kind});
        }
        self.state=next;
        Ok(&self.events[start..])
    }
    fn actor(state:&State, index:usize)->Result<Actor> {
        if index>=state.actor_count { return Err(Error::InvalidActor); }
        Ok(state.actors[index])
    }
    fn allowed(&self,state:&State,skill:Skill,target:usize)->Result<()> {
        let target_actor=Self::actor(state,target)?;
        if !target_actor.alive() { return Err(Error::TargetDead); }
        let same_team=state.actors[0].team==target_actor.team;
        match skill.target_rule {
            TargetRule::Ally if !same_team=>Err(Error::WrongTargetTeam),
            TargetRule::Foe if same_team=>Err(Error::WrongTargetTeam),
            _=>Ok(())
        }
    }
    fn finish(&self,state:&mut State,pending:Pending,out:&mut Vec<(u64,EventKind)>)->Result<()> {
        let skill=self.skill(pending.skill).ok_or(Error::InvalidSkill)?;
        state.pending=None;
        // Simplified target-invalid-at-resolution policy: fail, do not refund, do not recharge.
        if !Self::actor(state,pending.target)?.alive() {
            out.push((state.now_ms,EventKind::ActivationFailed{skill:pending.skill,reason:Failure::TargetDead}));
            return Ok(());
        }
        let ready=state.now_ms.checked_add(skill.recharge_ms).ok_or(Error::TimeOverflow)?;
        out.push((state.now_ms,EventKind::ActivationCompleted{skill:pending.skill,target:pending.target}));
        state.ready_ms[pending.skill]=ready;
        out.push((state.now_ms,EventKind::RechargeStarted{skill:pending.skill,ready_ms:ready}));
        Self::effect(state,pending.target,skill.effect,out)
    }
    fn effect(state:&mut State,target:usize,effect:Effect,out:&mut Vec<(u64,EventKind)>)->Result<()> {
        let actor=Self::actor(state,target)?;
        if !actor.alive() { return Err(Error::TargetDead); }
        match effect {
            Effect::Damage(requested) => {
                if requested>MAX_VITAL { return Err(Error::AmountLimit); }
                let actual=requested.min(actor.health);
                state.actors[target].health=actor.health-actual;
                out.push((state.now_ms,EventKind::DamageApplied{target,requested,actual,remaining:state.actors[target].health}));
                if state.actors[target].health==0 {
                    state.actors[target].energy=0;
                    out.push((state.now_ms,EventKind::Died{actor:target}));
                    if target==0 {
                        if let Some(pending)=state.pending.take() {
                            out.push((state.now_ms,EventKind::ActivationStoppedByDeath{skill:pending.skill}));
                        }
                    }
                }
            }
            Effect::Heal(requested) => {
                if requested>MAX_VITAL { return Err(Error::AmountLimit); }
                let actual=requested.min(actor.max_health-actor.health);
                state.actors[target].health=actor.health+actual;
                out.push((state.now_ms,EventKind::HealApplied{target,requested,actual,remaining:state.actors[target].health}));
            }
        }
        Ok(())
    }
    fn plan(&self,state:&mut State,command:Command,out:&mut Vec<(u64,EventKind)>)->Result<()> {
        match command {
            Command::AdvanceTo(time) => {
                if time<state.now_ms { return Err(Error::TimeRegression); }
                if let Some(pending)=state.pending {
                    if pending.finish_ms<=time {
                        state.now_ms=pending.finish_ms;
                        self.finish(state,pending,out)?;
                    }
                }
                state.now_ms=time;
                out.push((time,EventKind::TimeAdvanced));
            }
            Command::Use{skill:slot,target} => {
                let skill=self.skill(slot).ok_or(Error::InvalidSkill)?;
                if !state.actors[0].alive() { return Err(Error::CasterDead); }
                if state.pending.is_some() { return Err(Error::Busy); }
                self.allowed(state,skill,target)?;
                if state.now_ms<state.ready_ms[slot] { return Err(Error::Recharging); }
                if state.actors[0].energy<skill.energy_cost { return Err(Error::NotEnoughEnergy); }
                let finish_ms=state.now_ms.checked_add(skill.activation_ms).ok_or(Error::TimeOverflow)?;
                // Preflight both future completion and earlier interruption recharge overflow.
                finish_ms.checked_add(skill.recharge_ms).ok_or(Error::TimeOverflow)?;
                let remaining=state.actors[0].energy-skill.energy_cost;
                state.actors[0].energy=remaining;
                out.push((state.now_ms,EventKind::EnergySpent{actor:0,amount:skill.energy_cost,remaining}));
                out.push((state.now_ms,EventKind::ActivationStarted{skill:slot,target,finish_ms}));
                let pending=Pending{skill:slot,target,finish_ms};
                if skill.activation_ms==0 { self.finish(state,pending,out)?; }
                else { state.pending=Some(pending); }
            }
            Command::Interrupt => {
                let pending=state.pending.ok_or(Error::NoActivation)?;
                let skill=self.skill(pending.skill).ok_or(Error::InvalidSkill)?;
                let ready=state.now_ms.checked_add(skill.recharge_ms).ok_or(Error::TimeOverflow)?;
                state.pending=None; state.ready_ms[pending.skill]=ready;
                out.push((state.now_ms,EventKind::ActivationInterrupted{skill:pending.skill}));
                out.push((state.now_ms,EventKind::RechargeStarted{skill:pending.skill,ready_ms:ready}));
            }
            Command::Damage{target,amount}=>Self::effect(state,target,Effect::Damage(amount),out)?,
            Command::Heal{target,amount}=>Self::effect(state,target,Effect::Heal(amount),out)?,
        }
        Ok(())
    }
}
/// Documented skill numbers are a candidate subset; the attack is entirely synthetic.
/// No regeneration, armor, aftercast, Divine Favor, projectile or resurrection.
pub fn candidate_preset() -> Engine {
    let actors=[
        Actor{health:100,max_health:100,energy:20,max_energy:20,team:0},
        Actor{health:100,max_health:100,energy:0,max_energy:0,team:1},
    ];
    let skills=[
        Skill{energy_cost:5,activation_ms:1000,recharge_ms:2000,effect:Effect::Heal(70),
            target_rule:TargetRule::Ally,provenance:Provenance::OrisonRank12Candidate},
        Skill{energy_cost:5,activation_ms:500,recharge_ms:1000,effect:Effect::Damage(30),
            target_rule:TargetRule::Foe,provenance:Provenance::Synthetic},
    ];
    Engine::new(&actors,&skills).expect("fixed valid candidate preset")
}

