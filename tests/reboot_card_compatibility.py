"""Optional source-level comparison with the pinned CardWirthPy-Reboot checkout.

Runs actual methods with controlled dice and stubbed sprites/UI; does not run
the full native game. No original scenario or inn is opened.
"""
import ast
import itertools
import subprocess
from pathlib import Path
from types import SimpleNamespace as NS

ROOT = Path(__file__).resolve().parents[1]
REFERENCE = ROOT / "references" / "CardWirthPy-Reboot" / "cw"


def method(file, cls, name, *, prefix=None):
    path = REFERENCE / file
    tree = ast.parse(path.read_text(encoding="utf8"))
    cls_node = next(n for n in tree.body if isinstance(n, ast.ClassDef) and n.name == cls)
    fn = next(n for n in cls_node.body if isinstance(n, ast.FunctionDef) and n.name == name)
    if prefix is not None:
        fn.body = fn.body[:prefix]
    for n in ast.walk(fn):
        if isinstance(n, ast.arg):
            n.annotation = None
        elif isinstance(n, ast.FunctionDef):
            n.returns = None
    ns = dict(globals())
    exec(compile(ast.Module(body=[fn], type_ignores=[]), str(path), "exec"), ns)
    return ns[name]


class EffectBreakError(Exception):
    def __init__(self, consumecard):
        self.consumecard = consumecard


class ScenarioEndError(Exception):
    pass


def noop(*args, **kw):
    pass


class Character:
    def __init__(self, name, dead=False):
        self.name = name
        self.dead = dead
        self.status = "normal"

    def is_unconscious(self):
        return self.dead

    def is_vanished(self):
        return False

    def is_reversed(self):
        return False

    def is_alive(self):
        return not self.dead

    def is_active(self):
        return not self.dead

    def is_flagtrue(self):
        return True


class PlayerCard(Character):
    pass


class EnemyCard(Character):
    pass


class FriendCard(Character):
    pass


class MenuCard:
    pass


class Header:
    def __init__(self, kind, id, aptitude=0, uses=3):
        self.type, self.id, self.aptitude, self.uses = kind,id,aptitude,uses

    def get_uselimit(self):
        return self.uses, self.uses

    def get_vocation_val(self, character):
        return self.aptitude

    def set_uselimit(self, delta, **kw):
        self.uses += delta


class Dice:
    def __init__(self, rolls):
        self.rolls = iter(rolls)

    def roll(self):
        return next(self.rolls)


battle = NS(check_win=lambda:False)
runtime = NS(setting=NS(spend_noeffectcard=True), event=NS(is_changestate=False),
             is_playingscenario=lambda:False,is_battlestatus=lambda:True, battle=battle)
cw = NS(cwpy=runtime,POCKET_SKILL=0,
        character=NS(Character=Character),
        sprite=NS(card=NS(PlayerCard=PlayerCard,EnemyCard=EnemyCard,FriendCard=FriendCard,MenuCard=MenuCard)),
        battle=NS(BattleWinError=RuntimeError))
# Actual CAN_UNCONSCIOUS list, not a duplicate maintained by this test.
tree=ast.parse((REFERENCE/"effectmotion.py").read_text(encoding="utf8"))
CAN_UNCONSCIOUS=ast.literal_eval(next(n.value for n in tree.body if isinstance(n,ast.Assign)
    and any(isinstance(t,ast.Name) and t.id=="CAN_UNCONSCIOUS" for t in n.targets)))


def verify():
    # CardEvent.end: isolate the authentic consumption clause before variable cleanup.
    end=method("event.py","CardEvent","end",prefix=3)
    def spent(setting, changed, error=None, kind="ItemCard"):
        header=Header(kind,1)
        runtime.setting.spend_noeffectcard=setting
        runtime.event.is_changestate=changed
        end(NS(inusecard=header,error=error))
        return 3-header.uses
    for setting in (False,True):
        for changed in (False,True):
            assert spent(setting,changed)==int(setting or changed)
        assert spent(setting,True,EffectBreakError(False))==0
        assert spent(setting,True,EffectBreakError(True))==1
        assert spent(setting,True,ScenarioEndError(),"SkillCard")==0
        assert spent(setting,True,ScenarioEndError(),"ItemCard")==1
    # CardEvent.start sets changestate for battle use, independent of ignition.
    start=method("event.py","CardEvent","start",prefix=3)
    runtime.is_battlestatus=lambda:True
    start(NS())
    assert runtime.event.is_changestate
    runtime.is_battlestatus=lambda:False
    start(NS())
    assert not runtime.event.is_changestate
    # Menu-card keycode miss has no effect/state change; targetless Effect marks it.
    runtime.event.is_changestate=False
    runtime.play_sound=noop
    runtime.advlog=NS(effect_failed=noop)
    menu=method("event.py","CardEvent","run_menucardevent")
    menu(NS(inusecard=NS(get_keycodes=lambda:["Probe"]),ignition_menucardevent=lambda *a:False),MenuCard())
    assert not runtime.event.is_changestate
    assert [spent(s,False) for s in (False,True)]==[0,1]
    motion=method("event.py","CardEvent","effect_cardmotion",prefix=3)
    motion(NS(update_targets=noop,targets=[]))
    # Docstring and update_targets precede the empty-target guard.
    assert runtime.event.is_changestate
    print("Reboot use counts: setting off/on, key miss, targetless, battle, EffectBreak and end")

    skills=method("deck.py","Deck","get_skillcards")
    skill=Header("SkillCard",1,uses=3)
    actor=NS(get_pocketcards=lambda _:[skill])
    assert skills(NS(),actor,{skill:1})==[skill,skill]
    assert skills(NS(),actor,{skill:3})==[]
    decide=method("character.py","Character","decide_usecard")
    exchange=Header("ActionCard",0,6)
    weak=Header("SkillCard",1,-8)
    strong=Header("SkillCard",2,8)
    target=EnemyCard("A")
    actor=NS(_get_targetingbonus_and_targets=lambda h,t:(0,t))
    runtime.dice=Dice([5,1,5])
    # Normal cards evaluated first; -8 clamps to 0. Scores 5, 5, 5.
    assert decide(actor,[([target],exchange),([target],weak),([target],strong)])[1] is weak
    runtime.dice=Dice([1,1,1])
    assert decide(actor,[([target],exchange),([target],weak),([target],strong)])[1] is strong
    print("Reboot deck/selection: limit 3 minus hand 1 = 2; fixed dice, ties and exchange")

    # Reboot's target bonuses are not only an aptitude roll. Confirm the
    # actual life thresholds, already-planned healing and all-range behavior.
    get_bonus=method("character.py","Character","get_targetingbonus")
    choose_targets=method("character.py","Character","_get_targetingbonus_and_targets")
    cw.sprite.card.CWPyCard=Character
    battle.priorityacts=[]
    battle.priorityacts_beast=[]
    injured=PlayerCard("injured")
    critical=PlayerCard("critical")
    injured.get_lifeper=lambda:60
    critical.get_lifeper=lambda:10
    for c in (injured,critical):
        c.is_effective=lambda header,motion: True
        c.get_targetingbonus=lambda motion,beast=False,c=c:get_bonus(c,motion,beast)
    assert get_bonus(injured,"Heal")==-1 and get_bonus(critical,"Heal")==7
    assert get_bonus(injured,"Runaway")==3 and get_bonus(critical,"Runaway")==11
    heal=Header("SkillCard",3)
    heal.allrange=False
    chooser=NS(_get_motions=lambda header:[{"type":"Heal"}],
               _is_bonusedmtype=lambda name:name in ("Heal","Runaway"))
    assert choose_targets(chooser,heal,[injured,critical])==(7,[critical])
    heal.allrange=True
    assert choose_targets(chooser,heal,[injured,critical])==(7,[injured,critical])
    heal.allrange=False
    battle.priorityacts=[("Heal",[critical],None),("Heal",[critical],None)]
    assert get_bonus(critical,"Heal")==-2
    assert choose_targets(chooser,heal,[injured,critical])==(-1,[injured])
    assert choose_targets(chooser,heal,[injured,critical],beast=True)==(7,[critical])
    battle.priorityacts=[]
    print("Reboot target bonuses: critical healing, area preservation, duplicate plans, separate summon plans")

    # Actual pinned methods: initial beast plans are merged into the normal
    # list after the three independent group selections; clear_action removes
    # an actor's entries, not execution of its card.
    set_action=method("battle.py","BattleEngine","set_action")
    clear_action=method("character.py","Character","clear_action")
    actor=PlayerCard("planned")
    def plan():
        battle.priorityacts.append(("Heal",[critical],actor))
        battle.priorityacts_beast.append(("Heal",[injured],actor))
    battle.pmembers=[NS(decide_action=plan)];battle.fmembers=[];battle.emembers=[]
    battle.clear_priorityacts=lambda: (battle.priorityacts.clear(),battle.priorityacts_beast.clear())
    set_action(battle)
    assert get_bonus(critical,"Heal")==-1 and get_bonus(injured,"Heal")==-2
    assert not battle.priorityacts_beast
    clear_action(actor)
    assert not battle.priorityacts and actor.actiondata is None
    # A skill has one physical hand copy and two talon copies. Interruption
    # returns one to the bottom; a normal use removes it exactly once.
    deck_use=method("deck.py","Deck","use")
    deck=NS(hand=[skill],talon=[skill,skill])
    deck_use(deck,skill,False);assert not deck.hand and len(deck.talon)==3
    deck=NS(hand=[skill],talon=[skill,skill])
    deck_use(deck,skill,True);assert not deck.hand and len(deck.talon)==2
    adjust=method("character.py","Character","adjust_action")
    for sleep in (False,True):
        marks=[]
        actor.actiondata=None;actor.is_inactive=lambda **kw:True;actor.is_unconscious=lambda:False
        actor.is_paralyze=lambda:False;actor.is_sleep=lambda:sleep
        actor.deck=NS(throwaway=lambda:marks.append("redraw"),clear_nextcards=lambda:marks.append("clear"))
        adjust(actor);assert marks==(["redraw","clear"] if sleep else ["redraw"])
    print("Reboot deck use, bound/sleep reservation and initial priority merge verified")
    effective=method("character.py","Character","is_effective")
    cw.effectmotion=NS(is_noeffect=lambda element,target:element=="Blocked")
    for injured_state,silenced in ((False,False),(True,False),(False,True),(True,True)):
        target=PlayerCard("mixed")
        target.is_injuredall=lambda:injured_state
        target.is_silence=lambda:silenced
        assert effective(target,heal,{"type":"Heal","element":"All"})==injured_state
        assert effective(target,heal,{"type":"DisSilence","element":"All"})==silenced
        assert not effective(target,heal,{"type":"Heal","element":"Blocked"})
    print("Reboot mixed target eligibility confirmed per motion")

    # When actor A's attack kills enemy A, the next actor's scheduled
    # target stays A; check_enabledtarget removes it before target ignition.
    enabled=method("effectmotion.py","Effect","check_enabledtarget")
    a,b=EnemyCard("A"),EnemyCard("B")
    damage=NS(motions=[NS(type="Damage",has_addablebeast=lambda _:False,has_removablebeast=lambda _:False)])
    heal=NS(motions=[NS(type="Heal",has_addablebeast=lambda _:False,has_removablebeast=lambda _:False)])
    runtime.is_battlestatus=lambda:True
    use=method("character.py","Character","action")
    calls=[]
    def fighter(name):
        pc=PlayerCard(name)
        pc.deck=NS(set_used=lambda h:setattr(pc,"used",h),get_used=lambda:pc.used,use=lambda h,c:calls.append(("deck",name,c)))
        return pc
    pc1,pc2=fighter("P1"),fighter("P2")
    first,second=Header("ItemCard",1),Header("ItemCard",2)
    pet=NS(is_activewithstatus=lambda _:True)
    pc1.actiondata=([a],first,[])
    pc2.actiondata=([a],second,[([b],pet)])
    def first_use(targets,header):
        calls.append(("P1",targets[0].name))
        a.dead=True
        header.set_uselimit(-1)
        return True
    def second_use(targets,header):
        calls.append(("P2",targets[0].name))
        if header is pet:
            # No implicit re-selection. Actiondata remains aimed at A.
            return True
        assert not enabled(damage,targets[0])
        assert enabled(heal,targets[0])
        assert enabled(damage,b)
        header.set_uselimit(-1)
        return True
    pc1.use_card=first_use
    pc2.use_card=second_use
    use(pc1);use(pc2)
    assert calls==[("P1","A"),("deck","P1",True),("P2","B"),("P2","A"),("deck","P2",True)],calls
    assert first.uses==second.uses==2 and not b.dead
    print("Reboot action: summon first, existing target A retained, dead A invalid for damage; B stays alive")


if __name__=="__main__":
    revision = subprocess.check_output(["git","-C",str(REFERENCE.parent),"rev-parse","HEAD"],text=True).strip()
    assert revision=="9bb61f1afaf7ffe2dd3d1a7a1dffd6a4d71ddced",revision
    verify()
