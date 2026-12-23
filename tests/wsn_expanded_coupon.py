"""Special-string coupon writes share lookup and ordering with WSN branches."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from wsn_common_functions import fixture, branch, result


def change(tag, name, scope="Selected", value=0, expand=True, holding=""):
    return (f'<{tag} type="Coupon" coupon="{name}" targets="{scope}" '
            f'spchars="{expand}" value="{value}" holdingcoupon="{holding}"/>')


def chain(*commands):
    return '<ContentsLine>' + ''.join(commands) + '</ContentsLine>'


def menu(name, contents):
    return (f'<MenuCard><Property><Name>{name}</Name></Property><Events><Event><Ignitions><Number>1</Number>'
            f'</Ignitions><Contents>{contents}</Contents></Event></Events></MenuCard>')


def check(root):
    path = root / "coupon.wsn"
    inn = root / "coupon.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
        party=dict(money=0, backpack=[], members=[dict(name="Alice", level=8, coupons={"Z": 1, "A": 2}),
                                                 dict(name="Bob", level=8, coupons={"Z": 1, "A": 2})]))), encoding="utf8")
    definitions = ('<Flags><Flag default="True"><Name>F</Name><True>真</True><False>偽</False></Flag>'
        '<Flag default="True" spchars="True"><Name>Nested</Name><True>$S$</True><False>偽</False></Flag></Flags>'
        '<Steps><Step default="1"><Name>S</Name><Value>零</Value><Value>一</Value></Step></Steps>'
        '<Variants><Variant defaulttype="Number" defaultvalue="12"><Name>V</Name></Variant></Variants>')
    contents = chain(change("Get", "称号%F%$S$@V@", "Party", 4),
        change("Get", "入れ子%Nested%", "Party", 2), change("Get", "A", "Party", 8),
        change("Get", "literal@V@", "Party", 1, False),
        change("Get", "＠@V@", "Party", 5),
        change("Get", "保持者@V@", "CouponHolder", 6, holding="A"),
        change("Lose", "称号%F%$S$@V@", "Party"),
        branch('COUPONVALUE(1,"A") = 8 AND COUPONVALUE(2,"保持者12") = 6 AND '
               'FINDCOUPON(1,"称号*") = 0 AND FINDCOUPON(2,"literal@V@") > 0 AND '
               'FINDCOUPON(1,"＠12") = 0 AND FINDCOUPON(1,"入れ子一") > 0'))
    fixture(path, contents, definitions, menus='<MenuCards>'+menu("End",'<End complete="False"/>')+'</MenuCards>')
    opened, _, done = result(dict(command="start",path=str(path),inn_path=str(inn)),dict(command="choose",id=0),dict(command="click",id=0))
    assert opened["message"] == "yes" and done["inn_saved"], (opened,done)
    saved=json.loads(inn.read_text(encoding="utf8"))
    for member in saved["party"]["members"]:
        assert member["coupon_order"] == ["Z", "入れ子一", "A", "literal@V@", "保持者12"], member
        assert member["coupons"]["A"] == 8, member
    saved["party"]["members"] = saved["party"]["members"][:1]
    inn.write_text(json.dumps(saved), encoding="utf8")

    local = r'<Variants><Variant defaulttype="Number" defaultvalue="123"><Name>\Local\貯金</Name></Variant></Variants>'
    operation = chain(change("Get", r"個人資産@\Local\貯金@sp", value=3),
                     change("Get", "印#m", value=4), change("Lose", r"個人資産@\Local\貯金@sp"),
                     r'<Set type="Variant" variant="\Local\貯金"><Expression>456</Expression></Set>',
                     change("Get", r"個人資産@\Local\貯金@sp", value=7),
                     branch('COUPONVALUE(1,"印Alice") = 4 AND COUPONVALUE(1,"個人資産456sp") = 7 AND FINDCOUPON(1,"個人資産123sp") = 0'))
    card = ('<ItemCard><Property><Id>1</Id><Name>預金通帳</Name><Target>None</Target><UseLimit max="10">10</UseLimit></Property>'
            +local+'<Events><Event><Contents>'+operation+'</Contents></Event></Events></ItemCard>')
    fixture(path, "", definitions, card,
            menus='<MenuCards>'+menu("Get",'<Get type="Item" id="1" number="1" targets="Selected"/>')+menu("End",'<End complete="False"/>')+'</MenuCards>')
    start, got, checked, area, ended = result(dict(command="start",path=str(path),inn_path=str(inn)),dict(command="click",id=0),
        dict(command="use_item",member_slot=0,item_index=0),dict(command="choose",id=0),dict(command="click",id=1))
    assert checked["message"] == "yes" and ended["inn_saved"], checked
    member=json.loads(inn.read_text(encoding="utf8"))["party"]["members"][0]
    assert member["coupons"]["個人資産456sp"] == 7 and member["coupons"]["印Alice"] == 4, member


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        check(Path(directory))
    print("WSN expanded coupon and save ordering tests passed")
