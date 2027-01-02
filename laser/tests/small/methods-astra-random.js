"use strict";
// Reproducible per-step Node oracle. To refresh, run with the two constants below
// replaced by null, then paste the two lines printed by Node in their place.
const answers = ["TypeError: Property description must be an object: 12|","function/undefined/false/true|","false|","TypeError: Invalid property descriptor. Cannot both specify accessors and a value or writable attribute, #<Object>|","[1,2]|","|","true|","undefined/false/false/false|","1,2,a|","[[\"1\",12],[\"2\",11],[\"a\",10]]|","{\"a\":33}|","false|e","4/false/true/false|Dzdz","[[\"a\",33]]|","2/true/true/true|","TypeError: Setter must be a function: null|","undefined/false/false/false|Dzdz","TypeError: Cannot convert undefined or null to object|","{}|","11/true/false/false|Dzdz","true|e","a,b|","[[\"a\",13],[\"b\",5]]|kdagadbgb","[4,6]|","[[\"a\",1],[\"b\",2]]|","RangeError: from value|!","[object Array]|","[object Function]|","[object Object]|","false|d0","{\"a\":4}|","[]|","true|p","TypeError: Getter must be a function: 2|","{\"a\":1,\"b\":2}|","a,b|kdadb","[4]|","11/true/false/false|","TypeError: Object.defineProperty called on non-object|","0,2|","[9]|A","[[\"a\",9]]|A","[21]|kdagaA","-|d0","0,2,length|","7/false/true/false|EV","3/true/false/true|henumerablehconfigurablegconfigurablehvaluegvaluehwritablegwritablehgethset","TypeError: Cannot define property z, object is not extensible|","{\"a\":13,\"b\":5}|kdagadbgb","{\"0\":1,\"1\":2,\"2\":3}|kd0g0d1g1d2g2dlength","-|dSymbol(s)","Symbol(s)|","false|db","[[\"0\",4],[\"2\",6]]|","[[\"0\",1],[\"1\",2],[\"2\",3]]|kd0g0d1g1d2g2dlength","4/false/true/false|","true|P","0,1,2|kd0d1d2dlength","0,1,2,length|k","[[\"a\",21]]|kdagaA","[object Object]|gSymbol(Symbol.toStringTag)","false|dz","a|k","TypeError: Object.defineProperties called on non-object|","[12,11,10]|","true|da","0,1,2,length|kd0d1d2dlength","[object Array]|gSymbol(Symbol.toStringTag)","a|","a,b|k","10/true/true/true|","length,name,prototype,a|","{\"1\":12,\"2\":11,\"a\":10}|","-|","false|p","{\"a\":9}|A","-|dz","length,name,prototype|","|k","a|kda","false|dSymbol(s)","1/true/true/true|","7/false/true/false|EVDzdz","[33]|","[13,5]|kdagadbgb","-|da","8/true/true/true|","TypeError: Cannot define property z, object is not extensible|EV","[[\"a\",4]]|","{\"a\":21}|kdagaA","-|db","TypeError: Cannot define property z, object is not extensible|henumerablehconfigurablegconfigurablehvaluegvaluehwritablegwritablehgethset","33/false/true/false|","3/true/false/true|henumerablehconfigurablegconfigurablehvaluegvaluehwritablegwritablehgethsetDzdz","13/true/true/true|da","1/true/true/true|d0","4/true/true/true|","{\"0\":4,\"2\":6}|","true|d0","function/undefined/false/true|Dzdz","[1,2,3]|kd0g0d1g1d2g2dlength","false|da","[object Null]|","2/false/true/false|","function/undefined/true/true|","9/true/true/true|","1/false/true/false|","function/undefined/true/true|da","true|db","5/true/true/true|db"];
const order = "ĀāĂĂăĄąĀĆĂćĆĈĉĊċČčĂĎĂďĐĆĂđďĆĒĆēđĔĕĖĆėćĆĘĕąĖęĚĆěĜċČĆĒĆĆĝĞğęĠġĢģĤăĆĥĦĆĘħĂđđĐĦĨĩĪāĂăĂđćīĆĆęĂąĬĭĮĂįąĢćĜďġĠĆĂİČąĆđđċđęģıĭĦĂĆĲăĳĴĵĮġĶĆķĭĆĕĆĦĭĸĆĆķĹİĺĂĆĂĻĔđļğĂĕĂġąĩĽľđċđđĂĕĕħġĿĆĆğćĭĔĂāĆĀďĜĪĐĜĂĀĆġŀăĦĂġĆħĆŁďĆķęķĆļĂġąĝěĂłİĂįĤĀļĕĆġŃĆďăĂĆĂĥćĸęńĂďĜĥĆŅĐņĶđĂĂĆĆķĂĿĚĆđĆŇċĆĶĆđĂĆāĆęĂăĀĂĂňŉĜġċĆĆăĆČĆķĔĂĂčđħċāĀēĲĆĜĠăĂęćĺĜĢĵďġĂĆĆđĆđġļĦĆăŊċĶŋĆĒĆěěŌĂĂĒĒĂĂĂăĤĆďęđđĕĂęĘōĂĂĜĆĠćĕĥĆĆĂĆĂŎĥćģŏĮćĆōĆĆŊĠġĂĆŐďŉĂĀĆĂďĆĕđďŐĆĔġđĆĩńĮČőēĠĀńđĆŉćĄĈđĂğŒĦďĆńĦĆĦĆęĆļķĂĈĆĹĉĂĂĕąęĂńĮķŎĆĢœćĐħĦōđķĐĕďŔĂĿŉďăĳğāĜĵĂćōěıĳķĆġĠĳĤĂĭęĂċĆĮăŇĀĀăĒĆĽďĀćďĆĀĂĸđĦęĂĹĮĦĆĭŊĦĆńęāĕćęĆĬĠĽĊĆĆŏĆĮđĆĆĆģġĘăćĆŐįŕŖĖĥđĆĐĦĖĔĆĐćċĠĸĆĆĠĜĂĆŇŗŘŉĆĥďđćěĂĕāġġĔřęĒĆĮĦĺĆĦĒĀļĆŋŘĽĆķėŀĂĂĮĄďĆķąĆġĆĦĆĥąńĆģŉćĆĢŔěĆĦćđĔĿęĝċċĂĕċĆĆąĥďŉŗĸĀĆġŉŉĜěŏĽĆčċĔŃĔŇăĉęċĂăćğĠĆĔćĆİŉķĆĮđęāĝŉġĆġċąġĭŘĢĂńĕďĂěŒĂĂŚĆĕĆăĆĆŋāĬċĐĆĆŐăļĂĜįńĂĆŀĠĄĂŎńŎĆġļĂġĕĬĆĆďęŎćŀĆđĆĂđĆĂĆĆĆĆĆĜĂĂăċśōŉġċďĥĆęāČŉĦŜħąĀĆĆĆĂĂđĂąĮĭĘĆĆĕąŝŊĆĆĿĸĂĒĆŎĈĆĀććĊĆİĔĂĂŞĊĚĆĕĂĕĻĆĂķĆŎČĆńĲĄĐĆĤāĦĝĂōċĕĉġĀİĆāĆĤĂļĆđĀĂĕĂĆěĂĨăĒċĈńąĭĭĂİĆĂĵĂĀĜĮĥĆĳşđĕăĆĠņŎďĆŁđĽĂďėĂĀŠŎăľġňĆĂĆĆŌŐİĹěĆĂĆĕĆĂĆęĔăŒąĝăĔěĔĆŉĂĆĤķđĆĂęĦĴĤęąĂńŠĂŊċċįœĠġĕđĒąąąęįĀĐĂĆķłģĂĂšħąĆĀŋĥıřńĂŐŢĀĜġĳŠďęĂăąřđĆăĔĴķĆĂĆĸĆĆĂćđĂŉĭĚĀĂįďōľĆĂąĮĥĆĭĂţćęĂĕĩćŉďĆďĭĸčŉŅŀĔŔĆŌđďĂćńĂĂĆĸŒĆĂćıĆľĆċĢĆŗďńĆĆĆćďđąĞĆăĕŊŐĘĂĂĂćĆōċįĆĳćċĒĂŐĆğķįĂĆĀďĢĮŀĆĂęĆĠňġŋĜĬĆŁġĢĆąċĝďĂđĂŅĂŤĂĝĆĂĆĺăļŀłĵĆĢċĆĆŎńĆįđļķĭńďĀćĆĤįŉĸĆđİĆĂĂđĔĆĩĜĭĂĂĂĆāĂĨĮĭđĵăōĭŐęĥĂćŜĆŤĐĔĕĥŅŏĕĆĜĆĮĕĕĂıċğĻĂĠĜđęćĆĜĔĥĭċĠěĆĂĻċĀńćťĆĄĆśĕĂĥŦĆŀĂăđœąĆŐİĭŢĂĂāĕĐĢĆĈĆĕĒĥŐĕĈĶĆĒĂŉļĥĂĂŉĆĀĆĜćķĂŐŉįĠđċćĆĔāģĬěĆĀĆĀĐĆĻįŇţĀŉĉĕĚĊĕļġĩĻńĂĮĂġŏĆĕĻļćĕēăđĝňĂĺĭĆĂąĢĂĆċĕđĆăĦŦćĂĂśěĂĆąĳČđĆĂġŗĂĂŉĆĆćċĮĢćğŀĆĆťāłĂęĞŉŅĂĒŤĆĬĆĠĥĔċĆţĜĮŋķńĆĻĕĐĖĜăđŉġĂļĆĒĀāŚĆĂţĸĂĆđĆĂįŎĆĦĈĆăđěĝăĆăĆĆĆČĂĸĂńĔĆĕąĜąďĠĄĂİĀķńķĠŎĂęĂħėġĂěĝŤĮĀġĥĝēśŋĆĆİĆąąţĂĦţđĂăĒįąċĖĕđģĂĂĈŧĔďđąėċĮĂĐŏđďĆăŉĕĆĆęŉĆĆĂĆđĂďĕĆĂńăğĸċĕċğĺĆĆĂļĆĖĕćŨćŘāċĆĆĶœĄġĆĂŌĆĆĒąđġĮđĆĆŎĕĥĂăĦĻĂđĆŉđĳĒĜćřęďĈŊęĒěĂŌĄĂěĚĨĆćĔĆĘĆĢńďŎĿĐĆąŊķĊĀćđċķĜŐŒĻĆŎĆĽęŦĀķĆġċĆŏĭċęńğĆĆŒĆĆĆĂĆŇĘĀĂŐĆŁĂĦŇĆĆōĆāĆŀċĈĿĆęĆďđŉĆĘĆĂĂţšęĆĕĬĮĪċĆĂĠŐŗąĒĂĂćŤĂĥĂĆĂĸģŎěāġįĂġĂĭıĆĨŉĠĆĆĪĢĤĆĵģĕĮąĂĀĀĖĳĠĆĈĆąŝċĢĂĆđđĂĂĝĂĆĂąĽđŘćāĈĸįĂĂĆăŐąŉĆĆćđŀĈĆĕĆĆĕĹđŚćĕĹĂĆĆġĕćĂĸĆĸĆĀĠŃĕŉĆĸęĬĂďĚŘĩċđĂđĭļđĂľļġŁĝĊĆĽĆĂĠĆōĦĀĕđĽăĂđģėķĂĄĆĂĆđĂěĬĂĆđĆĀąĆďŐĆŊĂĆŃĆķĆĆĆĂĉťĠŎĆĂĥĽęĂĳŎĆķĂŒĂĆĽŐĆĆĂĨČŏħĮĀćĺĐŧćĆćĆļĦĦĕĆŒĥĠŎĂĮĆĆďĆęĮĮĂďčĺęĠĂĸĥāĥŉĂĆćŒĂšĠĆĵāňĆĮļłĆēłĂŉĺęĄđċįńĆũĦĂŔıĮĆĨĂġćĆĐāĆĆŇĂĆĂĆćţęľċğĆĀĘĸŊĈĔĦĭāĆġįĆņĂŎđēĆļĆĕĆĈŪĆāŔĂĀŉĻńĦĆćĂŐĆĆĆŉňĆĳńĐĂĆčĦĆĳđĔĹŚĎĀŨŃĸĕĆĸĂĬġąĄĆŌŇĂĕđćĂąĘęĠġēćšĈĥĳĆĐĆĀňĂŊĭĤţĜđťĜĳĥńĕĕħăįĞāĒķĂĆĥĜńąĕąćŉĊĀĨąĥĥĳĆĂŔĂĐīĆċĶĸĤĦłķŉĜĆğĂĂęĆĬňĂūġĂĆĕĐĆĤŉŉĆġġāĿĦŇĆīđďĽŇĆĎđĮĆĂŇŠđĂĂĘđļĂăĂŎĕĥĆČĥĲĂĢĔĆĆđōĦĂćİĮŤŊąĠČęŐăıĬŉĀŒĒĠŎĂŎĂćŇĆĤĊĂģĆŝęĆŋţĝĀģĂĆĂĂĂŏĹĆĆġĶĒđęńġďĈŉœŝğĥŨĂĆČĥĂĕġĝċĚĂęċĆĈŀŉĊĕĆĭĆĆćĔļńĆğĕĂćĆĀĆĆĝĸĆĀĆĽēęĦĸăĄĆŇĆŏĆćĜĂđĭĜĆŉĂŊĐĽĪąĂĆĂĆĸŗĆĒĂĽĦęĆřĉċĂąđĂŝęĆăĜŎĂĂĂŀĆŋĂĂĆĽĂıĥġĂċĂğĂđĺĿťŤĆĆĦĕĠţĆćĐĮśĢĠĆŨıŌŘĜĮŐŝĆĘŇŬĽĆćčĆęġĂţĈěĥĆĭĦĂłĕďŚĂĆăĆĂįĒđĬęĆġĂĕĆāńĆńŝĀĺĂĆĥĐĆăđĆķĆłĮłłĆăķāĠĂęćčĜċĜąĆŎČĆĝńĠąśŇĂĆďĆĂăĕċđęĒŉĂĦąĤĆĆĀđŉđĆĳāĆķĀđėĂĮćĆĂĆĠĵđĕĂļŎĆčŉĕĆĆďĈĕĕĆńĆţġĸĆĘŅđĔĂĂįĥđĕũŅćąľċĔŘĭĠāāŜďąĻķĴđĮĦġďđāĝĕġĀĂĂĭĂđĮĕĆđĂĂĽđĝĆČăļĂķđįīĕįĂĮĂĂġďđćĕĆĂķŎĆĝįĂłċĄĆĦĈţđĂĝĐĆĆĂĔĆļĆĀĂśĂŁĥĆłĠęġđćĩŉďĆĐĀċĆŉđĆġĉĳĉĂĀĦģĂķĂĕŀĭĦĆąĆĂĂĂĆĆęĂċĕĆąĪĀĘĂĄĂĆĂńĠīĆăĆņďĕŃśĀĂĂĆĶĝĕĦăąĵĊĠđĆĥĢŇĂŒēĢŐĂćļĂŎĕĢęāĆĥĲęķĂĮĄĂĸĖēĆĕĭĳĂāĽĂĦĆćċĂĩĆĪĆĸĀĂĂŉĂļšĆĂćĕĉŦğĂĆĆĆĕĆĆĸċĆĖđşčōŉĽāŌĆĐĭĢĆŎĹăĭĔĂęŠąĆďĆĆĀąđĐŏĂĂľċŊĺŐĜĳūĂĆĔĬĆćĀĄđĂĆċĂĄĂĮōĂČĂĆđķćĄđĆĥĆĂėąĜďĆŬĆĆċċďĦđĂĹđęŃġĆđċĂăęĦēďĆąĐĈŉĜċţąĂřńĆĆŉċĥŉĂŉğĆĂĦāđđĕĂćĂŌļĂōĕĆĉāĕĞĆđďĆţĂġĠĠńāĵįĆŤĴşĂĥŕŏįĦĜōĬĭĆĕŊıĿċĲĜģŀăĜŉĥĎŀćēČŏńćĩŎŎėġļčŎāĂļŋŋğċăĆĪďĊćďŅĜĆĂĂĦāčŉĜōĭĭİĳĀĥęŉŁĆňĂĆęĀœįĂĆŠĆĦĈĆĭĆćńģĦĔĐŉĕęĸńĆĆĂđĠĆĹĕĆľęĀńĈĐăĂĂěġĂďŘĆąĆĭŋĆāŇĭĐĠĨāĒĔňĆĠĆđĭđłĆăċĆĂĢĜĂĜĥďĄĆđĜćĂĦĆĆĆććąĜĄġıĀąĀĨĂĂĦōĆĂăāŒĆĂĂĺĺęĒģĆħġċĥďģŇĆœōĆĆŐďĆĹışĥĆĂĂŒĂĠĿŦŘĈĖĂĩŤĆĂĐĈđĆĵķŉěĆĆęĆŎćāšĴĂĆŉķŎĘĂĜĺĆĂōĆĆĚĐęĕĽċđĻķŃďĂĕŗĕĂĠĀćŬĴąįĨŏĕĨńĂċĆŝĆšăŎĂĥęāĕţŀĥĨĆĔćĭĕđđāńċĕŉĂœŢĆćĆţĆĸĂāġĕĆŐĂŪĂŉĆōđĆĮġČĆęĆěĴŎĬĸōĆĀŦĂĕĂĆŁĹŒĂĆİŞŇĆĆœĂńŏĆĆďĥěďĂŒŋĮăĆŎŐĶļĂŀľĦĂĸĭĆňđŢŦļŌŇĦķĄĂĂĀďĂŉęĆēœĂķğĆĂŗĂšŎġŎĂĆĂķĮŉĆğăĆăģŎĆĆĪďĠāĂĥĘŉġĕĈĆĢĆĂąĂćŨĻĘĠĖŤĂēĆĆĩĆĆİĂăĆŉċĆĕĄŘđŚĦĆāĆŝĆćĆġĠŖĤĞĆĢŁĘĆħďĀĠĂĂĕĕġĆđĂķćĠŜĂŎĮľĆăŝāĕĕĂĂĐĦŏĀďĴĆŁĂĽĥķġłĆķĆķĂĤĀĀăĆĕĠĆĂĐĕģĢġĺĆōĒāĶšđōćŔĦēĂĂĂĖĀāįńŐċĄŉĆĆįĂĆćįĆŉŉŉţđĆćĆĭĈĆįěĕıŉĆŌŅćąĂĄēĂĆĕĂąġĜńĸĮĆĀœōĭěĆĆāġłċĥĂňćķđĆĆĂĜĂġĂāŉĮĆďĂĆđĀČęĕŦĂŋĬĒŘđŉěĂĊďļĈĂćĆĠďĮđĀňĖąęıćĔĆąĆĠĂćŐĆŉœġŉĩĽĂĆġđěĻĐĆķĆıŞĪĆŉăĕĉĄćōćęċĂķĄćğŒĆŉĆŧďďŀĮĆīāĤćţĕĂĂŉįļĽĆńėēĐħĒęĮĄąİķŐċđĆĔŃďđăĂĂĆĭĆŋĽģĽįŁĩļĪĮĭŎįĆĆĕĪăĜđĸęĆĤĒćĆĆďıĆēġġĆńĂĂĉĂšŎěĂŏęĆĔįĦĬĆřĕĢĀĘĀćĆĒĭėĭĸĭĂāġĸĜĆĐāīćĂŠĐĆĘĆĐĆĬĐăĠńġĭĚęŗŝćŝĮĂđĮĂąěĆęĕĂċĕĆĂćċĒĂĘĆĆġĀŊĂŇęĂŖĳĂĆąĀďĂĆāĂĀăđďąĭĂĂćďďĂŒŉĂĀąĂąĈŀĶĂĂĳćġĆĂĆŅŇĂēńĆĂŒđĩŐĆĎĚōĜĠŇĕĆĀĢĆĴĂĉĆćĂĄĆăŏđĸĂľŔĔĦģğĂđĆĪŉĂđĆģăąŎĠąăĂĆńŎēŒįĀĸġġăĂĆĄćęĮŊĥĿĸĆĠċđāĂĂĆŭĂĆĐķķĂĆŚĄĥńŒęįģĆĕąąĪđĶĦķĆŦćĆĕďćņĸŀĆŦĕġĂĈćšĮŀĂĂĆĉČ";
let seed = 0x5eed1234, trace = "";
function pick(n) {
  seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
  return (seed >>> 8) % n;
}
const op = Object.prototype;
const sym = Symbol("s");
function trapped(o) {
  return new Proxy(o, {
    has(t,k) {trace+="h"+String(k);return Reflect.has(t,k)},
    get(t,k,r) {trace+="g"+String(k);return Reflect.get(t,k,r)},
    ownKeys(t) {trace+="k";return Reflect.ownKeys(t)},
    getOwnPropertyDescriptor(t,k) {trace+="d"+String(k);return Reflect.getOwnPropertyDescriptor(t,k)},
    defineProperty(t,k,d) {trace+="D"+String(k);return Reflect.defineProperty(t,k,d)},
    getPrototypeOf(t) {trace+="p";return Reflect.getPrototypeOf(t)},
    isExtensible(t) {trace+="e";return Reflect.isExtensible(t)},
    preventExtensions(t) {trace+="P";return Reflect.preventExtensions(t)}
  });
}
function target(t) {
  switch(t) {
    case 0:return {a:1,b:2,[sym]:9};
    case 1:return [4,,6];
    case 2:return function F(x,y){return y};
    case 3:return class K {static a=4};
    case 4:return trapped({a:13,b:5});
    case 5:return Object.freeze({a:1,b:2});
    case 6:return null;
    case 7:return {get a(){trace+="A";delete this.b;return 9},b:2};
    case 8:return trapped([1,2,3]);
    case 9:return Object.create(null,{a:{enumerable:true,value:33}});
    case 10:return {a:10,2:11,1:12,[sym]:8};
    default:return trapped({get a(){trace+="A";return 21}});
  }
}
function descriptor(d) {
  switch(d) {
    case 0:return {};
    case 1:return {value:4,enumerable:true};
    case 2:return {get(){return 5},configurable:true};
    case 3:return {writable:false};
    case 4:return {get:2};
    case 5:return {set:null};
    case 6:return {get:undefined,value:9};
    case 7:return 12;
    case 8:return {get enumerable(){trace+="E";return true},get value(){trace+="V";return 7}};
    case 9:return trapped({configurable:true,writable:true,value:3});
    case 10:return {get value(){trace+="!";throw new RangeError("from value")}};
    default:return Object.create({value:11},{writable:{value:true}});
  }
}
function describe(d) {
  if (!d) return "-";
  const v = "value" in d ? String(d.value)+"/"+d.writable : typeof d.get+"/"+typeof d.set;
  return v+"/"+d.enumerable+"/"+d.configurable;
}
function step(method,o,key,d) {
  switch(method) {
    case 0:return Object.keys(o).join();
    case 1:return JSON.stringify(Object.values(o));
    case 2:return JSON.stringify(Object.entries(o));
    case 3:return Object.hasOwn(o,key);
    case 4:return op.hasOwnProperty.call(o,key);
    case 5:return op.propertyIsEnumerable.call(o,key);
    case 6:return describe(Object.getOwnPropertyDescriptor(o,key));
    case 7:return Object.getOwnPropertySymbols(o).map(String).join();
    case 8:return Object.getOwnPropertyNames(o).join();
    case 9:return JSON.stringify(Object.assign({},o));
    case 10:return Object.isFrozen(o);
    case 11:return Object.isSealed(o);
    case 12:return Object.isExtensible(o);
    case 13:return Object.getPrototypeOf(o)===op;
    case 14:return op.isPrototypeOf(o);
    case 15:return op.toString.call(o);
    case 16:return Object.preventExtensions(o)===o;
    case 17:return Object.keys(Object.getOwnPropertyDescriptors(o)).join();
    case 18:return Object.is(o,o);
    case 19:return describe(Object.getOwnPropertyDescriptor(Object.create(o,{z:d}),"z"));
    case 20:Object.defineProperties(o,{z:d});break;
    default:Object.defineProperty(o,"z",d);break;
  }
  return describe(Object.getOwnPropertyDescriptor(o,"z"));
}
const outputs=[], misses=[];
let sum=0, bad=0, indices="";
for(let i=0;i<4096;i++) {
  const m=pick(26),t=pick(12),d=pick(12),k=["a","b","0","z",sym][pick(5)];
  trace="";
  let value;
  try {value=String(step(m,target(t),k,descriptor(d)))} catch(e){value=e.name+": "+e.message}
  const actual=value+"|"+trace;
  for(let p=0;p<actual.length;p++) sum=(Math.imul(31,sum)+actual.charCodeAt(p))>>>0;
  if (answers===null) {
    let id=outputs.indexOf(actual);
    if (id===-1) {id=outputs.length;outputs.push(actual)}
    indices+=String.fromCharCode(256+id);
  } else {
    const expected=answers[order.charCodeAt(i)-256];
    if (actual!==expected) {
      if(bad++<6)misses.push([i,m,t,d,String(k),actual,expected]);
    }
  }
}
if (answers===null) {
  console.log("const answers = "+JSON.stringify(outputs)+";");
  console.log("const order = "+JSON.stringify(indices)+";");
} else console.log("4096 steps",sum,bad,JSON.stringify(misses));
