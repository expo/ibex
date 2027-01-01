// The name of a function expression cannot be set, from parameters and the body.
var probeParams, setParams, probeBody, setBody;
var func = function f(_ = (probeParams = function () { return f }, setParams = function () { f = null })) { probeBody = function () { return f }; setBody = function () { f = null } };
func(); console.log(probeParams() === func); try { setParams(); console.log("nothing") } catch (e) { console.log(e.name) } console.log(probeParams() === func, probeBody() === func); try { setBody(); console.log("nothing") } catch (e) { console.log(e.name) }
