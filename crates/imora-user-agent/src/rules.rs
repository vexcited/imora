//! generated from ua-parser-js 2.0.10 `defaultRegexes`, keeping only browser.name, os.name and device.type.
//! each prop carries the capture index rgxMapper hands it.

use super::{Group, Prop};

pub(super) const BROWSER: &[Group] = &[
    Group { regexes: &[(r"\b(?:crmo|crios)\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("Mobile Chrome"))] },
    Group { regexes: &[(r"webview.+edge\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("Edge WebView"))] },
    Group { regexes: &[(r"edg(?:e|ios|a)?\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("Edge"))] },
    Group {
        regexes: &[
            (r"(opera mini)\/([-\w\.]+)", "i"),
            (r"(opera [mobiletab]{3,6})\b.+version\/([-\w\.]+)", "i"),
            (r"(opera)(?:.+version\/|[\/ ]+)([\w\.]+)", "i"),
        ],
        props: &[(1, Prop::Capture)],
    },
    Group { regexes: &[(r"opios[\/ ]+([\w\.]+)", "i")], props: &[(2, Prop::Fixed("Opera Mini"))] },
    Group { regexes: &[(r"\bop(?:rg)?x\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("Opera GX"))] },
    Group { regexes: &[(r"\bopr\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("Opera"))] },
    Group {
        regexes: &[(r"\bb[ai]*d(?:uhd|[ub]*[aekoprswx]{5,6})[\/ ]?([\w\.]+)", "i")],
        props: &[(2, Prop::Fixed("Baidu"))],
    },
    Group { regexes: &[(r"\b(?:mxbrowser|mxios|myie2)\/?([-\w\.]*)\b", "i")], props: &[(2, Prop::Fixed("Maxthon"))] },
    Group {
        regexes: &[
            (r"(kindle)\/([\w\.]+)", "i"),
            (r"(lunascape|maxthon|netfront|jasmine|blazer|sleipnir)[\/ ]?([\w\.]*)", "i"),
            (r"(avant|iemobile|slim(?:browser|boat|jet))[\/ ]?([\d\.]*)", "i"),
            (r"(?:ms|\()(ie) ([\w\.]+)", "i"),
            (
                r"(atlas|flock|rockmelt|midori|epiphany|silk|skyfire|bolt|iron|vivaldi|iridium|phantomjs|bowser|qupzilla|falkon|rekonq|puffin|whale(?!.+naver)|qqbrowserlite|duckduckgo|klar|helio|(?=comodo_)?dragon|otter|dooble|(?:hi|lg |ovi|qute)browser|palemoon)\/v?([-\w\.]+)",
                "i",
            ),
            (r"(brave)(?: chrome)?\/([\d\.]+)", "i"),
            (r"(aloha|heytap|ovi|115|surf|qwant)browser\/([\d\.]+)", "i"),
            (r"(qwant)(?:ios|mobile)\/([\d\.]+)", "i"),
            (r"(ecosia|weibo)(?:__| \w+@)([\d\.]+)", "i"),
        ],
        props: &[(1, Prop::Capture)],
    },
    Group { regexes: &[(r"quark(?:pc)?\/([-\w\.]+)", "i")], props: &[(2, Prop::Fixed("Quark"))] },
    Group { regexes: &[(r"\bddg\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("DuckDuckGo"))] },
    Group {
        regexes: &[(r"(?:\buc? ?browser|(?:juc.+)ucweb| ucpc)[\/ ]?([\w\.]+)", "i")],
        props: &[(2, Prop::Fixed("UCBrowser"))],
    },
    Group {
        regexes: &[
            (r"microm.+\bqbcore\/([\w\.]+)", "i"),
            (r"\bqbcore\/([\w\.]+).+microm", "i"),
            (r"micromessenger\/([\w\.]+)", "i"),
        ],
        props: &[(2, Prop::Fixed("WeChat"))],
    },
    Group { regexes: &[(r"konqueror\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("Konqueror"))] },
    Group { regexes: &[(r"trident.+rv[: ]([\w\.]{1,9})\b.+like gecko", "i")], props: &[(2, Prop::Fixed("IE"))] },
    Group { regexes: &[(r"ya(?:search)?browser\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("Yandex"))] },
    Group { regexes: &[(r"slbrowser\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("Smart Lenovo Browser"))] },
    Group {
        regexes: &[(r"(av(?:ast|g|ira))\/([\w\.]+)", "i")],
        props: &[(1, Prop::Replace(r"(.+)", "", "$1 Secure Browser"))],
    },
    Group { regexes: &[(r"norton\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("Norton Private Browser"))] },
    Group { regexes: &[(r"\bfocus\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("Firefox Focus"))] },
    Group { regexes: &[(r" mms\/([\w\.]+)$", "i")], props: &[(2, Prop::Fixed("Opera Neon"))] },
    Group { regexes: &[(r" opt\/([\w\.]+)$", "i")], props: &[(2, Prop::Fixed("Opera Touch"))] },
    Group { regexes: &[(r"coc_coc\w+\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("Coc Coc"))] },
    Group { regexes: &[(r"dolfin\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("Dolphin"))] },
    Group { regexes: &[(r"coast\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("Opera Coast"))] },
    Group { regexes: &[(r"miuibrowser\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("MIUI Browser"))] },
    Group { regexes: &[(r"fxios\/([\w\.-]+)", "i")], props: &[(2, Prop::Fixed("Mobile Firefox"))] },
    Group { regexes: &[(r"\bqihoobrowser\/?([\w\.]*)", "i")], props: &[(2, Prop::Fixed("360"))] },
    Group { regexes: &[(r"\b(qq)\/([\w\.]+)", "i")], props: &[(1, Prop::Replace(r"(.+)", "", "$1Browser"))] },
    Group {
        regexes: &[(r"(oculus|sailfish|huawei|vivo|pico)browser\/([\w\.]+)", "i")],
        props: &[(1, Prop::Replace(r"(.+)", "", "$1 Browser"))],
    },
    Group { regexes: &[(r" HBPC\/([\w\.]+)", "")], props: &[(2, Prop::Fixed("Huawei Browser"))] },
    Group { regexes: &[(r"samsungbrowser\/([\w\.]+)", "i")], props: &[(2, Prop::Fixed("Samsung Internet"))] },
    Group { regexes: &[(r"metasr[\/ ]?([\d\.]+)", "i")], props: &[(2, Prop::Fixed("Sogou Explorer"))] },
    Group { regexes: &[(r"(sogou)mo\w+\/([\d\.]+)", "i")], props: &[(1, Prop::Fixed("Sogou Mobile"))] },
    Group {
        regexes: &[
            (r"(electron)\/([\w\.]+) safari", "i"),
            (r"(tesla)(?: qtcarbrowser|\/(20\d\d\.[-\w\.]+))", "i"),
            (r"m?(qqbrowser|2345(?=browser|chrome|explorer))\w*[\/ ]?v?([\w\.]+)", "i"),
        ],
        props: &[(1, Prop::Capture)],
    },
    Group { regexes: &[(r"(lbbrowser|luakit|rekonq|steam(?= (clie|tenf|gameo)))", "i")], props: &[(1, Prop::Capture)] },
    Group { regexes: &[(r"ome\/([\w\.]+).+(iron(?= saf)|360(?=[es]e$))", "i")], props: &[(2, Prop::Capture)] },
    Group {
        regexes: &[(r"((?:fban\/fbios|fb_iab\/fb4a)(?!.+fbav)|;fbav\/([\w\.]+);)", "i")],
        props: &[(1, Prop::Fixed("Facebook"))],
    },
    Group {
        regexes: &[
            (r"(kakao(?:talk|story))[\/ ]([\w\.]+)", "i"),
            (r"(naver)\(.*?(\d+\.[\w\.]+).*\)", "i"),
            (r"(daum)apps[\/ ]([\w\.]+)", "i"),
            (r"safari (line)\/([\w\.]+)", "i"),
            (r"\b(line)\/([\w\.]+)\/iab", "i"),
            (r"(alipay)client\/([\w\.]+)", "i"),
            (r"(twitter)(?:and| f.+e\/([\w\.]+))", "i"),
            (r"(bing)(?:web|sapphire)\/([\w\.]+)", "i"),
            (r"(instagram|snapchat|klarna)[\/ ]([-\w\.]+)", "i"),
        ],
        props: &[(1, Prop::Capture)],
    },
    Group { regexes: &[(r"\bgsa\/([\w\.]+) .*safari\/", "i")], props: &[(2, Prop::Fixed("GSA"))] },
    Group {
        regexes: &[(r"(?:musical_ly|trill)(?:.+app_?version\/|_)([\w\.]+)", "i")],
        props: &[(2, Prop::Fixed("TikTok"))],
    },
    Group { regexes: &[(r"\[(linkedin)app\]", "i")], props: &[(1, Prop::Capture)] },
    Group {
        regexes: &[(r"(zalo(?:app)?)[\/\sa-z]*([\w\.-]+)", "i")],
        props: &[(1, Prop::Replace(r"(.+)", "", "Zalo"))],
    },
    Group { regexes: &[(r"(chromium)[\/ ]([-\w\.]+)", "i")], props: &[(1, Prop::Capture)] },
    Group { regexes: &[(r"ome-(lighthouse)$", "i")], props: &[(1, Prop::Capture)] },
    Group { regexes: &[(r"headlesschrome(?:\/([\w\.]+)| )", "i")], props: &[(2, Prop::Fixed("Chrome Headless"))] },
    Group { regexes: &[(r"wv\).+chrome\/([\w\.]+).+edgw\/", "i")], props: &[(2, Prop::Fixed("Edge WebView2"))] },
    Group { regexes: &[(r"; wv\).+(chrome)\/([\w\.]+)", "i")], props: &[(1, Prop::Fixed("Chrome WebView"))] },
    Group {
        regexes: &[(r"droid.+ version\/([\w\.]+)\b.+(?:mobile safari|safari)", "i")],
        props: &[(2, Prop::Fixed("Android Browser"))],
    },
    Group { regexes: &[(r"chrome\/([\w\.]+) mobile", "i")], props: &[(2, Prop::Fixed("Mobile Chrome"))] },
    Group {
        regexes: &[(r"(chrome|omniweb|arora|[tizenoka]{5} ?browser)\/v?([\w\.]+)", "i")],
        props: &[(1, Prop::Capture)],
    },
    Group {
        regexes: &[(r"version\/([\w\.\,]+) .*mobile(?:\/\w+ | ?)safari", "i")],
        props: &[(2, Prop::Fixed("Mobile Safari"))],
    },
    Group { regexes: &[(r"iphone .*mobile(?:\/\w+ | ?)safari", "i")], props: &[(1, Prop::Fixed("Mobile Safari"))] },
    Group { regexes: &[(r"version\/([\w\.\,]+) .*(safari)", "i")], props: &[(2, Prop::Capture)] },
    Group { regexes: &[(r"webkit.+?(mobile ?safari|safari)(\/[\w\.]+)", "i")], props: &[(1, Prop::Capture)] },
    Group { regexes: &[(r"(webkit|khtml)\/([\w\.]+)", "i")], props: &[(1, Prop::Capture)] },
    Group {
        regexes: &[(r"(?:mobile|tablet);.*(firefox)\/([\w\.-]+)", "i")],
        props: &[(1, Prop::Fixed("Mobile Firefox"))],
    },
    Group { regexes: &[(r"(navigator|netscape\d?)\/([-\w\.]+)", "i")], props: &[(1, Prop::Fixed("Netscape"))] },
    Group { regexes: &[(r"(wolvic|librewolf)\/([\w\.]+)", "i")], props: &[(1, Prop::Capture)] },
    Group { regexes: &[(r"mobile vr; rv:([\w\.]+)\).+firefox", "i")], props: &[(2, Prop::Fixed("Firefox Reality"))] },
    Group {
        regexes: &[
            (r"ekiohf.+(flow)\/([\w\.]+)", "i"),
            (r"(swiftfox)", "i"),
            (r"(icedragon|iceweasel|camino|chimera|fennec|maemo browser|minimo|conkeror)[\/ ]?([\w\.\+]+)", "i"),
            (r"(seamonkey|k-meleon|icecat|iceape|firebird|phoenix|basilisk|waterfox)\/([-\w\.]+)$", "i"),
            (r"(firefox)\/([\w\.]+)", "i"),
            (r"(mozilla)\/([\w\.]+(?= .+rv\:.+gecko\/\d+)|[0-4][\w\.]+(?!.+compatible))", "i"),
            (
                r"(amaya|dillo|doris|icab|ladybird|lynx|mosaic|netsurf|obigo|polaris|w3m|(?:go|ice|up)[\. ]?browser)[-\/ ]?v?([\w\.]+)",
                "i",
            ),
            (r"\b(links) \(([\w\.]+)", "i"),
        ],
        props: &[(1, Prop::Capture)],
    },
    Group { regexes: &[(r"(cobalt)\/([\w\.]+)", "i")], props: &[(1, Prop::Capture)] },
];

pub(super) const OS: &[Group] = &[
    Group { regexes: &[(r"(windows nt) (6\.[23]); arm", "i")], props: &[(1, Prop::Replace(r"N", "", "R"))] },
    Group {
        regexes: &[
            (r"(windows (?:phone|mobile|iot))(?: os)?[\/ ]?([\d\.]*( se)?)", "i"),
            (r"(windows)[\/ ](1[01]|2000|3\.1|7|8(\.1)?|9[58]|me|server 20\d\d( r2)?|vista|xp)", "i"),
        ],
        props: &[(1, Prop::Capture)],
    },
    Group {
        regexes: &[(r"windows nt ?([\d\.\)]*)(?!.+xbox)", "i"), (r"\bwin(?=3| ?9|n)(?:nt| 9x )?([\d\.;]*)", "i")],
        props: &[(2, Prop::Fixed("Windows"))],
    },
    Group { regexes: &[(r"(windows ce)\/?([\d\.]*)", "i")], props: &[(1, Prop::Capture)] },
    Group {
        regexes: &[
            (r"[adehimnop]{4,7}\b(?:.*os ([\w]+) like mac|; opera)", "i"),
            (
                r"(?:ios;fbsv|ios(?=.+ip(?:ad|hone)|.+apple ?tv)|ip(?:ad|hone)(?: |.+i(?:pad)?)os|apple ?tv.+ios)[\/ ]([\w\.]+)",
                "i",
            ),
            (r"\btvos ?([\w\.]+)", "i"),
            (r"cfnetwork\/.+darwin", "i"),
        ],
        props: &[(2, Prop::Fixed("iOS"))],
    },
    Group {
        regexes: &[(r"(mac os x) ?([\w\. ]*)", "i"), (r"(macintosh|mac_powerpc\b)(?!.+(haiku|morphos))", "i")],
        props: &[(1, Prop::Fixed("macOS"))],
    },
    Group { regexes: &[(r"android ([\d\.]+).*crkey", "i")], props: &[(2, Prop::Fixed("Chromecast Android"))] },
    Group { regexes: &[(r"fuchsia.*crkey\/([\d\.]+)", "i")], props: &[(2, Prop::Fixed("Chromecast Fuchsia"))] },
    Group {
        regexes: &[(r"crkey\/([\d\.]+).*devicetype\/smartspeaker", "i")],
        props: &[(2, Prop::Fixed("Chromecast SmartSpeaker"))],
    },
    Group { regexes: &[(r"linux.*crkey\/([\d\.]+)", "i")], props: &[(2, Prop::Fixed("Chromecast Linux"))] },
    Group { regexes: &[(r"crkey\/([\d\.]+)", "i")], props: &[(2, Prop::Fixed("Chromecast"))] },
    Group { regexes: &[(r"droid ([\w\.]+)\b.+(android[- ]x86)", "i")], props: &[(2, Prop::Capture)] },
    Group {
        regexes: &[(r"(ubuntu) ([\w\.]+) like android", "i")],
        props: &[(1, Prop::Replace(r"(.+)", "", "$1 Touch"))],
    },
    Group {
        regexes: &[
            (r"(harmonyos)[\/ ]?([\d\.]*)", "i"),
            (
                r"(android|bada|blackberry|kaios|maemo|meego|openharmony|qnx|rim tablet os|sailfish|series40|symbian|tizen)\w*[-\/\.; ]?([\d\.]*)",
                "i",
            ),
        ],
        props: &[(1, Prop::Capture)],
    },
    Group { regexes: &[(r"\(bb(10);", "i")], props: &[(2, Prop::Fixed("BlackBerry"))] },
    Group {
        regexes: &[(r"(?:symbian ?os|symbos|s60(?=;)|series ?60)[-\/ ]?([\w\.]*)", "i")],
        props: &[(2, Prop::Fixed("Symbian"))],
    },
    Group {
        regexes: &[(
            r"mozilla\/[\d\.]+ \((?:mobile[;\w ]*|tablet|tv|[^\)]*(?:viera|lg(?:l25|-d300)|alcatel ?o.+|y300-f1)); rv:([\w\.]+)\).+gecko\/",
            "i",
        )],
        props: &[(2, Prop::Fixed("Firefox OS"))],
    },
    Group {
        regexes: &[
            (r"\b(?:hp)?wos(?:browser)?\/([\w\.]+)", "i"),
            (r"webos(?:[ \/]?|\.tv-20(?=2[2-9]))(\d[\d\.]*)", "i"),
        ],
        props: &[(2, Prop::Fixed("webOS"))],
    },
    Group { regexes: &[(r"web0s;.+?(?:chr[o0]me|safari)\/(\d+)", "i")], props: &[(2, Prop::Fixed("webOS"))] },
    Group { regexes: &[(r"watch(?: ?os[,\/ ]|\d,\d\/)([\d\.]+)", "i")], props: &[(2, Prop::Fixed("watchOS"))] },
    Group { regexes: &[(r"cros [\w]+(?:\)| ([\w\.]+)\b)", "i")], props: &[(2, Prop::Fixed("Chrome OS"))] },
    Group { regexes: &[(r"kepler ([\w\.]+); (aft|aeo)", "i")], props: &[(2, Prop::Fixed("Vega OS"))] },
    Group {
        regexes: &[
            (r"(netrange)mmh", "i"),
            (r"(nettv)\/(\d+\.[\w\.]+)", "i"),
            (r"(nintendo|playstation) (\w+)", "i"),
            (r"(xbox); +xbox ([^\);]+)", "i"),
            (r"(pico) .+os([\w\.]+)", "i"),
            (r"\b(joli|palm)\b ?(?:os)?\/?([\w\.]*)", "i"),
            (r"linux.+(mint)[\/\(\) ]?([\w\.]*)", "i"),
            (r"(mageia|vectorlinux|fuchsia|arcaos|arch(?= ?linux))[;l ]([\d\.]*)", "i"),
            (
                r"([kxln]?ubuntu|debian|suse|opensuse|gentoo|slackware|fedora|mandriva|centos|pclinuxos|red ?hat|zenwalk|linpus|raspbian|plan 9|minix|risc os|contiki|deepin|manjaro|elementary os|sabayon|linspire|knoppix)(?: gnu[\/ ]linux)?(?: enterprise)?(?:[- ]linux)?(?:-gnu)?[-\/ ]?(?!chrom|package)([-\w\.]*)",
                "i",
            ),
            (r"((?:open)?solaris)[-\/ ]?([\w\.]*)", "i"),
            (r"\b(aix)[; ]([1-9\.]{0,4})", "i"),
            (r"(hurd|linux|morphos)(?: (?:arm|x86|ppc)\w*| ?)([\w\.]*)", "i"),
            (r"(gnu) ?([\w\.]*)", "i"),
            (r"\b([-frentopcghs]{0,5}bsd|dragonfly)[\/ ]?(?!amd|[ix346]{1,2}86)([\w\.]*)", "i"),
            (r"(haiku) ?(r\d)?", "i"),
        ],
        props: &[(1, Prop::Capture)],
    },
    Group { regexes: &[(r"(sunos) ?([\d\.]*)", "i")], props: &[(1, Prop::Fixed("Solaris"))] },
    Group {
        regexes: &[(r"\b(beos|os\/2|amigaos|openvms|hp-ux|serenityos)", "i"), (r"(unix) ?([\w\.]*)", "i")],
        props: &[(1, Prop::Capture)],
    },
];

pub(super) const DEVICE: &[Group] = &[
    Group {
        regexes: &[(r"\b(sch-i[89]0\d|shw-m380s|sm-[ptx]\w{2,4}|gt-[pn]\d{2,4}|sgh-t8[56]9|nexus 10)", "i")],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group {
        regexes: &[
            (r"\b((?:s[cgp]h|gt|sm)-(?![lr])\w+|sc[g-]?[\d]+a?|galaxy nexus)", "i"),
            (r"samsung[- ]((?!sm-[lr]|browser)[-\w]+)", "i"),
            (r"sec-(sgh\w+)", "i"),
        ],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group { regexes: &[(r"(?:\/|\()(ip(?:hone|od)[\w, ]*)[\/\);]", "i")], props: &[(3, Prop::Fixed("mobile"))] },
    Group {
        regexes: &[(r"\b(?:ios|apple\w+)\/.+[\(\/](ipad)", "i"), (r"\b(ipad)[\d,]*[;\] ].+(mac |i(pad)?)os", "i")],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group { regexes: &[(r"(macintosh);", "i")], props: &[] },
    Group { regexes: &[(r"\b(sh-?[altvz]?\d\d[a-ekm]?)", "i")], props: &[(3, Prop::Fixed("mobile"))] },
    Group {
        regexes: &[(r"\b((?:brt|eln|hey2?|gdi|jdn)-a?[lnw]09|(?:ag[rm]3?|jdn2|kob2)-a?[lw]0[09]hn)(?: bui|\)|;)", "i")],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group { regexes: &[(r"honor([-\w ]+)[;\)]", "i")], props: &[(3, Prop::Fixed("mobile"))] },
    Group {
        regexes: &[(
            r"\b((?:ag[rs][2356]?k?|bah[234]?|bg[2o]|bt[kv]|cmr|cpn|db[ry]2?|jdn2|got|kob2?k?|mon|pce|scm|sht?|[tw]gr|vrd)-[ad]?[lw][0125][09]b?|605hw|bg2-u03|(?:gem|fdr|m2|ple|t1)-[7a]0[1-4][lu]|t1-a2[13][lw]|mediapad[\w\. ]*(?= bui|\)))\b(?!.+d\/s)",
            "i",
        )],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group {
        regexes: &[
            (r"(?:huawei) ?([-\w ]+)[;\)]", "i"),
            (r"\b(nexus 6p|\w{2,4}e?-[atu]?[ln][\dx][\dc][adnt]?)\b(?!.+d\/s)", "i"),
        ],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group {
        regexes: &[
            (r"oid[^\)]+; (2[\dbc]{4}(182|283|rp\w{2})[cgl]|m2105k81a?c)(?: bui|\))", "i"),
            (r"\b(?:xiao)?((?:red)?mi[-_ ]?pad[\w- ]*)(?: bui|\))", "i"),
        ],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group {
        regexes: &[
            (r"\b; (\w+) build\/hm\1", "i"),
            (r"\b(hm[-_ ]?note?[_ ]?(?:\d\w)?) bui", "i"),
            (
                r"oid[^\)]+; (redmi[\-_ ]?(?:note|k)?[\w_ ]+|m?[12]\d[01]\d\w{3,6}|poco[\w ]+|(shark )?\w{3}-[ah]0|qin ?[1-3](s\+|ultra| pro)?)( bui|; wv|\))",
                "i",
            ),
            (
                r"\b(mi[-_ ]?(?:a\d|one|one[_ ]plus|note|max|cc)?[_ ]?(?:\d{0,2}\w?)[_ ]?(?:plus|se|lite|pro)?( 5g|lte)?)(?: bui|\))",
                "i",
            ),
            (r"; ([\w ]+) miui\/v?\d", "i"),
        ],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group {
        regexes: &[
            (
                r"droid.+; (cph2[3-6]\d[13579]|((gm|hd)19|(ac|be|in|kb)20|(d[en]|eb|le|mt)21|ne22)[0-2]\d|p[g-l]\w[1m]10)\b",
                "i",
            ),
            (r"(?:one)?(?:plus)? (a\d0\d\d)(?: b|\))", "i"),
        ],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group {
        regexes: &[
            (r"; (\w+) bui.+ oppo", "i"),
            (r"\b(cph[12]\d{3}|p(?:af|c[al]|d\w|e[ar])[mt]\d0|x9007|a101op)\b", "i"),
        ],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group { regexes: &[(r"\b(opd2(\d{3}a?))(?: bui|\))", "i")], props: &[(3, Prop::Fixed("tablet"))] },
    Group {
        regexes: &[(r"(vivo (5r?|6|8l?|go|one|s|x[il]?[2-4]?)[\w\+ ]*)(?: bui|\))", "i")],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group {
        regexes: &[(r"; vivo (\w+)(?: bui|\))", "i"), (r"\b(v[12]\d{3}\w?[at])(?: bui|;)", "i")],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group { regexes: &[(r"\b(rmx[1-3]\d{3})(?: bui|;|\))", "i")], props: &[(3, Prop::Fixed("mobile"))] },
    Group {
        regexes: &[
            (
                r"(ideatab[-\w ]+|602lv|d-42a|a101lv|a2109a|a3500-hv|s[56]000|pb-6505[my]|tb-?x?\d{3,4}(?:f[cu]|xu|[av])|yt\d?-[jx]?\d+[lfmx])( bui|;|\)|\/)",
                "i",
            ),
            (r"lenovo ?(b[68]0[08]0-?[hf]?|tab(?:[\w- ]+?)|tb[\w-]{6,7})( bui|;|\)|\/)", "i"),
        ],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group { regexes: &[(r"lenovo[-_ ]?([-\w ]+?)(?: bui|\)|\/)", "i")], props: &[(3, Prop::Fixed("mobile"))] },
    Group {
        regexes: &[
            (r"\b(milestone|droid(?:[2-4x]| (?:bionic|x2|pro|razr))?:?( 4g)?)\b[\w ]+build\/", "i"),
            (r"\bmot(?:orola)?[- ]([\w\s]+)(\)| bui)", "i"),
            (r"((?:moto(?! 360)[-\w\(\) ]+|xt\d{3,4}[cgkosw\+]?[-\d]*|nexus 6)(?= bui|\)))", "i"),
        ],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group { regexes: &[(r"\b(mz60\d|xoom[2 ]{0,2}) build\/", "i")], props: &[(3, Prop::Fixed("tablet"))] },
    Group {
        regexes: &[(r"\b(?:lg)?([vl]k\-?\d{3}) bui| 3\.[-\w; ]{10}lg?-([06cv9]{3,4})", "i")],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group {
        regexes: &[
            (r"(lm(?:-?f100[nv]?|-[\w\.]+)(?= bui|\))|nexus [45])", "i"),
            (r"\blg[-e;\/ ]+(?!.*(?:browser|netcast|android tv|watch|webos))(\w+)", "i"),
            (r"\blg-?([\d\w]+) bui", "i"),
        ],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group { regexes: &[(r"(nokia) (t[12][01])", "i")], props: &[(3, Prop::Fixed("tablet"))] },
    Group {
        regexes: &[
            (r"(?:maemo|nokia).*(n900|lumia \d+|rm-\d+)", "i"),
            (r"nokia[-_ ]?(([-\w\. ]*?))( bui|\)|;|\/)", "i"),
        ],
        props: &[(2, Prop::Fixed("mobile"))],
    },
    Group { regexes: &[(r"(pixel (c|tablet))\b", "i")], props: &[(3, Prop::Fixed("tablet"))] },
    Group {
        regexes: &[(
            r"droid.+;(?: google)? (g(01[13]a|020[aem]|025[jn]|1b60|1f8f|2ybb|4s1m|576d|5nz6|8hhn|8vou|a02099|c15s|d1yq|e2ae|ec77|gh2x|kv4x|p4bc|pj41|r83y|tt9q|ur25|wvk6)|pixel[\d ]*a?( pro)?( xl)?( fold)?( \(5g\))?)( bui|\))",
            "i",
        )],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group { regexes: &[(r"(google) (pixelbook( go)?)", "i")], props: &[] },
    Group {
        regexes: &[(
            r"droid.+; (a?\d[0-2]{2}so|[c-g]\d{4}|so[-gl]\w+|xq-\w\w\d\d)(?= bui|\).+chrome\/(?![1-6]{0,1}\d\.))",
            "i",
        )],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group {
        regexes: &[(r"sony tablet [ps]", "i"), (r"\b(?:sony)?sgp\w+(?: bui|\))", "i")],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group {
        regexes: &[
            (r"(alexa)webm", "i"),
            (r"(kf[a-z]{2}wi|aeo(?!bc)\w\w)( bui|\))", "i"),
            (r"(kf[a-z]+)( bui|\)).+silk\/", "i"),
        ],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group { regexes: &[(r"((?:sd|kf)[0349hijorstuw]+)( bui|\)).+silk\/", "i")], props: &[(3, Prop::Fixed("mobile"))] },
    Group { regexes: &[(r"(playbook);[-\w\),; ]+(rim)", "i")], props: &[(3, Prop::Fixed("tablet"))] },
    Group {
        regexes: &[(r"\b((?:bb[a-f]|st[hv])100-\d)", "i"), (r"(?:blackberry|\(bb10;) (\w+)", "i")],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group {
        regexes: &[(r"(?:\b|asus_)(transfo[prime ]{4,10} \w+|eeepc|slider \w+|nexus 7|padfone|p00[cj])", "i")],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group { regexes: &[(r" (z[bes]6[027][012][km][ls]|zenfone \d\w?)\b", "i")], props: &[(3, Prop::Fixed("mobile"))] },
    Group { regexes: &[(r"(nexus 9)", "i")], props: &[(3, Prop::Fixed("tablet"))] },
    Group {
        regexes: &[
            (r"(htc)[-;_ ]{1,2}([\w ]+(?=\)| bui)|\w+)", "i"),
            (r"(zte)[- ]([\w ]+?)(?: bui|\/|\))", "i"),
            (r"(alcatel|geeksphone|nexian|panasonic(?!(?:;|\.))|sony(?!-bra))[-_ ]?([-\w]*)", "i"),
        ],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group {
        regexes: &[
            (r"tcl (xess p17aa)", "i"),
            (
                r"droid [\w\.]+; ((?:8[14]9[16]|9(?:0(?:48|60|8[01])|1(?:3[27]|66)|2(?:6[69]|9[56])|466))[gqswx])(_\w(\w|\w\w))?(\)| bui)",
                "i",
            ),
        ],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group {
        regexes: &[(
            r"droid [\w\.]+; (418(?:7d|8v)|5087z|5102l|61(?:02[dh]|25[adfh]|27[ai]|56[dh]|59k|65[ah])|a509dl|t(?:43(?:0w|1[adepqu])|50(?:6d|7[adju])|6(?:09dl|10k|12b|71[efho]|76[hjk])|7(?:66[ahju]|67[hw]|7[045][bh]|71[hk]|73o|76[ho]|79w|81[hks]?|82h|90[bhsy]|99b)|810[hs]))(_\w(\w|\w\w))?(\)| bui)",
            "i",
        )],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group {
        regexes: &[(r"(itel) ((\w+))", "i")],
        props: &[(3, Prop::Map(&[("tablet", &["p10001l", "w7001"]), ("*", &["mobile"])], Some("mobile")))],
    },
    Group { regexes: &[(r"droid.+; ([ab][1-7]-?[0178a]\d\d?)", "i")], props: &[(3, Prop::Fixed("tablet"))] },
    Group {
        regexes: &[(r"droid.+; (m[1-5] note) bui", "i"), (r"\bmz-([-\w]{2,})", "i")],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group { regexes: &[(r"; ((?:power )?armor(?:[\w ]{0,8}))(?: bui|\))", "i")], props: &[(3, Prop::Fixed("mobile"))] },
    Group {
        regexes: &[(r"; (energy ?\w+)(?: bui|\))", "i"), (r"; energizer ([\w ]+)(?: bui|\))", "i")],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group {
        regexes: &[(r"; cat (b35);", "i"), (r"; (b15q?|s22 flip|s48c|s62 pro)(?: bui|\))", "i")],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group { regexes: &[(r"((?:new )?andromax[\w- ]+)(?: bui|\))", "i")], props: &[(3, Prop::Fixed("mobile"))] },
    Group { regexes: &[(r"droid.+; (a(in)?(0(15|59|6[35])|142)p?)", "i")], props: &[(3, Prop::Fixed("mobile"))] },
    Group {
        regexes: &[
            (r"; (x67 5g|tikeasy \w+|ac[1789]\d\w+)( b|\))", "i"),
            (r"archos ?(5|gamepad2?|([\w ]*[t1789]|hello) ?\d+[\w ]*)( b|\))", "i"),
        ],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group {
        regexes: &[(r"archos ([\w ]+)( b|\))", "i"), (r"; (ac[3-6]\d\w{2,8})( b|\))", "i")],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group {
        regexes: &[(r"blackview ([-\w ]+)( b|\))", "i"), (r"; (bv\d{4}[-\w ]*)( b|\))", "i")],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group { regexes: &[(r"; (n159v)", "i")], props: &[(3, Prop::Fixed("mobile"))] },
    Group {
        regexes: &[(r"((revvl[ \w\+]+|tm(?:rv|af)\w*[45]g(?:tb)?))( b|\))", "i")],
        props: &[(2, Prop::Test(r"ta?b", "i", "tablet", "mobile"))],
    },
    Group {
        regexes: &[
            (r"(imo) (tab \w+)", "i"),
            (r"(infinix|tecno) (x1101b?|p904|dp(7c|8d|10a)( pro)?|p70[1-3]a?|p904|t1101)", "i"),
        ],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group {
        regexes: &[
            (
                r"(blackberry|benq|palm(?=\-)|sonyericsson|acer|asus(?! zenw)|dell|jolla|meizu|motorola|polytron|tecno|micromax|advan)[-_ ]?([-\w]*)",
                "i",
            ),
            (r"; (blu|coolpad|cubot|hmd|imo|infinix|lava|oneplus|tcl|wiko)[_ ]([-\w\+ ]+?)(?: bui|\)|; r)", "i"),
            (r"(hp) ([\w ]+\w)", "i"),
            (r"(microsoft); (lumia[\w ]+)", "i"),
            (r"(oppo) ?([\w ]+) bui", "i"),
            (r"(hisense) ([ehv][\w ]+)\)", "i"),
            (r"droid[^;]+; (philips)[_ ]([sv-x][\d]{3,4}[xz]?)", "i"),
        ],
        props: &[(3, Prop::Fixed("mobile"))],
    },
    Group {
        regexes: &[
            (r"(kobo)\s(ereader|touch)", "i"),
            (r"(hp).+(touchpad(?!.+tablet)|tablet)", "i"),
            (r"(kindle)\/([\w\.]+)", "i"),
        ],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group { regexes: &[(r"(surface duo)", "i")], props: &[(3, Prop::Fixed("tablet"))] },
    Group { regexes: &[(r"droid [\d\.]+; (fp\du?)(?: b|\))", "i")], props: &[(3, Prop::Fixed("mobile"))] },
    Group {
        regexes: &[(r"((?:tegranote|shield t(?!.+d tv))[\w- ]*?)(?: b|\))", "i")],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group { regexes: &[(r"(sprint) (\w+)", "i")], props: &[(3, Prop::Fixed("mobile"))] },
    Group { regexes: &[(r"(kin\.[onetw]{3})", "i")], props: &[(3, Prop::Fixed("mobile"))] },
    Group {
        regexes: &[(r"droid.+; ([c6]+|et5[16]|mc[239][23]x?|vc8[03]x?)\)", "i")],
        props: &[(3, Prop::Fixed("tablet"))],
    },
    Group { regexes: &[(r"droid.+; (ec30|ps20|tc[2-8]\d[kx])\)", "i")], props: &[(3, Prop::Fixed("mobile"))] },
    Group {
        regexes: &[(r"(philips)[\w ]+tv", "i"), (r"smart-tv.+(samsung)", "i")],
        props: &[(2, Prop::Fixed("smarttv"))],
    },
    Group { regexes: &[(r"hbbtv.+maple;(\d+)", "i")], props: &[(3, Prop::Fixed("smarttv"))] },
    Group {
        regexes: &[(r"(vizio)(?: |.+model\/)(\w+-\w+)", "i"), (r"tcast.+(lg)e?. ([-\w]+)", "i")],
        props: &[(3, Prop::Fixed("smarttv"))],
    },
    Group {
        regexes: &[(r"(nux; netcast.+smarttv|lg (netcast\.tv-201\d|android tv))", "i")],
        props: &[(2, Prop::Fixed("smarttv"))],
    },
    Group { regexes: &[(r"(apple) ?tv", "i")], props: &[(3, Prop::Fixed("smarttv"))] },
    Group { regexes: &[(r"crkey.*devicetype\/chromecast", "i")], props: &[(3, Prop::Fixed("smarttv"))] },
    Group { regexes: &[(r"crkey.*devicetype\/([^/]*)", "i")], props: &[(3, Prop::Fixed("smarttv"))] },
    Group { regexes: &[(r"fuchsia.*crkey", "i")], props: &[(3, Prop::Fixed("smarttv"))] },
    Group { regexes: &[(r"crkey", "i")], props: &[(3, Prop::Fixed("smarttv"))] },
    Group { regexes: &[(r"(portaltv)", "i")], props: &[(3, Prop::Fixed("smarttv"))] },
    Group { regexes: &[(r"droid.+aft(\w+)( bui|\))", "i")], props: &[(3, Prop::Fixed("smarttv"))] },
    Group { regexes: &[(r"(shield \w+ tv)", "i")], props: &[(3, Prop::Fixed("smarttv"))] },
    Group {
        regexes: &[(r"\(dtv[\);].+(aquos)", "i"), (r"(aquos-tv[\w ]+)\)", "i")],
        props: &[(3, Prop::Fixed("smarttv"))],
    },
    Group { regexes: &[(r"(bravia[\w ]+)( bui|\))", "i")], props: &[(3, Prop::Fixed("smarttv"))] },
    Group { regexes: &[(r"(mi(tv|box)-?\w+) bui", "i")], props: &[(3, Prop::Fixed("smarttv"))] },
    Group { regexes: &[(r"Hbbtv.*(technisat) (.*);", "i")], props: &[(3, Prop::Fixed("smarttv"))] },
    Group {
        regexes: &[
            (r"\b(roku)[\dx]*[\)\/]((?:dvp-)?[\d\.]*)", "i"),
            (r"hbbtv\/\d+\.\d+\.\d+ +\([\w\+ ]*; *([\w\d][^;]*);([^;]*)", "i"),
        ],
        props: &[(3, Prop::Fixed("smarttv"))],
    },
    Group { regexes: &[(r"(playstation \w+)", "i")], props: &[(3, Prop::Fixed("console"))] },
    Group { regexes: &[(r"\b(xbox(?: one)?(?!; xbox))[\); ]", "i")], props: &[(3, Prop::Fixed("console"))] },
    Group {
        regexes: &[
            (r"(ouya)", "i"),
            (r"(nintendo) (\w+)", "i"),
            (r"(retroid) (pocket ([^\)]+))", "i"),
            (r"(valve).+(steam deck)", "i"),
            (r"droid.+; ((shield|rgcube|gr0006))( bui|\))", "i"),
        ],
        props: &[(3, Prop::Fixed("console"))],
    },
    Group { regexes: &[(r"\b(sm-[lr]\d\d[0156][fnuw]?s?|gear live)\b", "i")], props: &[(3, Prop::Fixed("wearable"))] },
    Group {
        regexes: &[(r"((pebble))app", "i"), (r"(asus|google|lg|oppo|xiaomi) ((pixel |zen)?watch[\w ]*)( bui|\))", "i")],
        props: &[(3, Prop::Fixed("wearable"))],
    },
    Group { regexes: &[(r"(ow(?:19|20)?we?[1-3]{1,3})", "i")], props: &[(3, Prop::Fixed("wearable"))] },
    Group { regexes: &[(r"(watch)(?: ?os[,\/]|\d,\d\/)[\d\.]+", "i")], props: &[(3, Prop::Fixed("wearable"))] },
    Group { regexes: &[(r"(opwwe\d{3})", "i")], props: &[(3, Prop::Fixed("wearable"))] },
    Group { regexes: &[(r"(moto 360)", "i")], props: &[(3, Prop::Fixed("wearable"))] },
    Group { regexes: &[(r"(smartwatch 3)", "i")], props: &[(3, Prop::Fixed("wearable"))] },
    Group { regexes: &[(r"(g watch r)", "i")], props: &[(3, Prop::Fixed("wearable"))] },
    Group { regexes: &[(r"droid.+; (wt63?0{2,3})\)", "i")], props: &[(3, Prop::Fixed("wearable"))] },
    Group { regexes: &[(r"droid.+; (glass) \d", "i")], props: &[(3, Prop::Fixed("xr"))] },
    Group { regexes: &[(r"(pico) ([\w ]+) os\d", "i")], props: &[(3, Prop::Fixed("xr"))] },
    Group { regexes: &[(r"(quest( \d| pro)?s?).+vr", "i")], props: &[(3, Prop::Fixed("xr"))] },
    Group { regexes: &[(r"mobile vr; rv.+firefox", "i")], props: &[(1, Prop::Fixed("xr"))] },
    Group { regexes: &[(r"(tesla)(?: qtcarbrowser|\/[-\w\.]+)", "i")], props: &[(2, Prop::Fixed("embedded"))] },
    Group { regexes: &[(r"(aeobc)\b", "i")], props: &[(3, Prop::Fixed("embedded"))] },
    Group { regexes: &[(r"(homepod).+mac os", "i")], props: &[(3, Prop::Fixed("embedded"))] },
    Group { regexes: &[(r"windows iot", "i")], props: &[(1, Prop::Fixed("embedded"))] },
    Group {
        regexes: &[(r"droid.+; ([\w- ]+) (4k|android|smart|google)[- ]?tv", "i")],
        props: &[(2, Prop::Fixed("smarttv"))],
    },
    Group {
        regexes: &[(r"\b((4k|android|smart|opera)[- ]?tv|tv; rv:|large screen[\w ]+safari)\b", "i")],
        props: &[(1, Prop::Fixed("smarttv"))],
    },
    Group {
        regexes: &[(r"droid .+?; ([^;]+?)(?: bui|; wv\)|\) applew|; hmsc).+?(mobile|vr|\d) safari", "i")],
        props: &[(2, Prop::Map(&[("mobile", &["Mobile"]), ("xr", &["VR"]), ("*", &["tablet"])], Some("tablet")))],
    },
    Group { regexes: &[(r"\b((tablet|tab)[;\/]|focus\/\d(?!.+mobile))", "i")], props: &[(1, Prop::Fixed("tablet"))] },
    Group {
        regexes: &[(r"(phone|mobile(?:[;\/]| [ \w\/\.]*safari)|pda(?=.+windows ce))", "i")],
        props: &[(1, Prop::Fixed("mobile"))],
    },
    Group { regexes: &[(r"droid .+?; ([\w\. -]+)( bui|\))", "i")], props: &[] },
];
