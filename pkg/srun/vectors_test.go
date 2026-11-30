package srun

import (
	"encoding/json"
	"errors"
	"flag"
	"os"
	"path/filepath"
	"testing"
)

var updateVectors = flag.Bool("update-vectors", false, "regenerate ../../testdata/srun_vectors.json from Go reference implementation")

type protocolVectors struct {
	HMACMD5        []hmacVector         `json:"hmac_md5"`
	SHA1           []sha1Vector         `json:"sha1"`
	InfoAndChksum  []infoChksumVector   `json:"info_and_chksum"`
	LoginSucceeded []loginSuccessVector `json:"login_succeeded"`
	ParseLoginInfo []loginInfoVector    `json:"parse_login_info"`
	ParseHomePage  []homePageVector     `json:"parse_home_page"`
	ParseMACAuth   []macAuthVector      `json:"parse_mac_auth"`
	NormalizeMAC   []normalizeMACVector `json:"normalize_mac"`
	Redact         []redactVector       `json:"redact"`
	ProxyConflict  []proxyVector        `json:"proxy_conflict"`
}

type hmacVector struct {
	Password string `json:"password"`
	Token    string `json:"token"`
	Expected string `json:"expected"`
}

type sha1Vector struct {
	Input    string `json:"input"`
	Expected string `json:"expected"`
}

type infoChksumVector struct {
	Username       string `json:"username"`
	Password       string `json:"password"`
	IP             string `json:"ip"`
	AcID           string `json:"acid"`
	Challenge      string `json:"challenge"`
	ExpectedMD5    string `json:"expected_md5"`
	ExpectedInfo   string `json:"expected_info"`
	ExpectedChksum string `json:"expected_chksum"`
}

type loginSuccessVector struct {
	Res      string `json:"res"`
	Err      string `json:"err"`
	ErrMsg   string `json:"err_msg"`
	Expected bool   `json:"expected"`
}

type loginInfoVector struct {
	Body         string  `json:"body"`
	IP           string  `json:"ip"`
	ExpectOnline bool    `json:"expect_online"`
	Username     string  `json:"username,omitempty"`
	Balance      string  `json:"balance,omitempty"`
	UsedMB       float64 `json:"used_mb,omitempty"`
	MAC          string  `json:"mac,omitempty"`
}

type sessionVector struct {
	ID  string `json:"id"`
	MAC string `json:"mac"`
}

type homePageVector struct {
	HTML              string          `json:"html"`
	ExpectedFieldName string          `json:"expected_field_name"`
	ExpectedToken     string          `json:"expected_token"`
	ExpectedSessions  []sessionVector `json:"expected_sessions"`
}

type macAuthEntryVector struct {
	MAC string `json:"mac"`
	Raw string `json:"raw"`
}

type macAuthVector struct {
	HTML              string               `json:"html"`
	ExpectedFieldName string               `json:"expected_field_name"`
	ExpectedToken     string               `json:"expected_token"`
	ExpectedEntries   []macAuthEntryVector `json:"expected_entries"`
}

type normalizeMACVector struct {
	Input    string `json:"input"`
	Expected string `json:"expected"`
}

type redactVector struct {
	Input    string `json:"input"`
	Expected string `json:"expected"`
}

type proxyVector struct {
	ErrorText string `json:"error_text"`
	Expected  bool   `json:"expected"`
}

func buildReferenceVectors(t *testing.T) protocolVectors {
	t.Helper()

	hmacInputs := [][2]string{
		{"password", "token"},
		{"Pass@123!#", "6c2f9e0a1b3d4e5f"},
		{"", "abc"},
	}
	var hmacVecs []hmacVector
	for _, in := range hmacInputs {
		hmacVecs = append(hmacVecs, hmacVector{
			Password: in[0],
			Token:    in[1],
			Expected: hmacMD5Hex(in[0], in[1]),
		})
	}

	sha1Inputs := []string{"test", "nwafu-srun", ""}
	var sha1Vecs []sha1Vector
	for _, in := range sha1Inputs {
		sha1Vecs = append(sha1Vecs, sha1Vector{
			Input:    in,
			Expected: sha1Hex(in),
		})
	}

	infoInputs := []struct {
		u, p, ip, acid, ch string
	}{
		{"2024010001", "Secret123", "10.130.6.94", "1", "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"},
		{`user"test`, `pass\word`, "10.0.0.1", "1", "challenge"},
		{"alice", "p", "172.26.1.2", "2", "k"},
	}
	var infoVecs []infoChksumVector
	for _, in := range infoInputs {
		c := &Client{
			Username: in.u,
			Password: in.p,
			IP:       in.ip,
			AcID:     in.acid,
		}
		md5Hex := hmacMD5Hex(in.p, in.ch)
		info, err := c.getInfoString(in.ch)
		if err != nil {
			t.Fatalf("getInfoString failed: %v", err)
		}
		chksum := sha1Hex(c.chksumAdd(in.ch, md5Hex, info))
		infoVecs = append(infoVecs, infoChksumVector{
			Username:       in.u,
			Password:       in.p,
			IP:             in.ip,
			AcID:           in.acid,
			Challenge:      in.ch,
			ExpectedMD5:    md5Hex,
			ExpectedInfo:   info,
			ExpectedChksum: chksum,
		})
	}

	return protocolVectors{
		HMACMD5:       hmacVecs,
		SHA1:          sha1Vecs,
		InfoAndChksum: infoVecs,
		LoginSucceeded: []loginSuccessVector{
			{"ok", "", "", true},
			{"", "ok", "", true},
			{"Authentication success,Welcome!", "", "", true},
			{"Authentication Success,Welcome!", "login_error", "", true},
			{"login_error", "login_error", "Authentication success,Welcome!", true},
			{"login_error", "login_error", "E2553: Password is error", false},
			{"login_error", "login_error", "E2553: Password is unsuccessful", false},
			{"unsuccessful", "", "", false},
			{"", "", "Welcome back!", true},
			{"", "", "authentication failed", false},
			{"E2553: Password is error", "login_error", "", false},
			{"", "", "", false},
			{"login_error", "login_error", "", false},
		},
		ParseLoginInfo: []loginInfoVector{
			{
				Body:         `jQuery112402812915({"error":"ok","user_name":"2024010001","user_balance":25.50,"sum_bytes":123456789,"user_mac":"AA-BB-CC-DD-EE-FF"})`,
				IP:           "10.130.6.94",
				ExpectOnline: true,
				Username:     "2024010001",
				Balance:      "25.50",
				UsedMB:       123.456789,
				MAC:          "aa:bb:cc:dd:ee:ff",
			},
			{
				Body:         `jQuery112402812915({"error":"ok","user_name":"student","user_balance":0,"sum_bytes":0})`,
				IP:           "10.130.1.2",
				ExpectOnline: true,
				Username:     "student",
				Balance:      "0",
				UsedMB:       0,
				MAC:          "",
			},
			{
				Body:         `jQuery112402812915({"error":"not_online_error"})`,
				IP:           "10.130.1.2",
				ExpectOnline: false,
			},
		},
		ParseHomePage: []homePageVector{
			{
				HTML: `<html><head><meta name="csrf-param" content="_csrf-8800"><meta name="csrf-token" content="tok-home-1"></head><body>` +
					`<a href="/home/delete?id=101&amp;user_mac=AA%3ABB%3ACC%3ADD%3AEE%3A01">下线</a>` +
					`<a href="/home/delete?id=102&user_mac=aa:bb:cc:dd:ee:01">下线</a>` +
					`<a href="/home/delete?id=103&amp;user_mac=11-22-33-44-55-66">下线</a></body></html>`,
				ExpectedFieldName: "_csrf-8800",
				ExpectedToken:     "tok-home-1",
				ExpectedSessions: []sessionVector{
					{ID: "101", MAC: "AA:BB:CC:DD:EE:01"},
					{ID: "102", MAC: "aa:bb:cc:dd:ee:01"},
					{ID: "103", MAC: "11-22-33-44-55-66"},
				},
			},
			{
				HTML: `<html><head><meta content="tok-meta" name="csrf-token"></head><body>` +
					`<input type="hidden" name="_csrf-portal" value="tok-hidden"></body></html>`,
				ExpectedFieldName: "_csrf-portal",
				ExpectedToken:     "tok-hidden",
				ExpectedSessions:  []sessionVector{},
			},
		},
		ParseMACAuth: []macAuthVector{
			{
				HTML: `<html><head><meta name="csrf-param" content="_csrf-8800"><meta name="csrf-token" content="tok123"></head><body>` +
					`<a href="/user/delete-mac-auth?mac=AA-BB-CC-DD-EE-01">删除</a>` +
					`<a href="/user/delete-mac-auth?mac=aa%3Abb%3Acc%3Add%3Aee%3A02">删除</a>` +
					`<a href="/user/delete-mac-auth?mac=AA-BB-CC-DD-EE-01">删除</a></body></html>`,
				ExpectedFieldName: "_csrf-8800",
				ExpectedToken:     "tok123",
				ExpectedEntries: []macAuthEntryVector{
					{MAC: "aa:bb:cc:dd:ee:01", Raw: "AA-BB-CC-DD-EE-01"},
					{MAC: "aa:bb:cc:dd:ee:02", Raw: "aa:bb:cc:dd:ee:02"},
				},
			},
		},
		NormalizeMAC: []normalizeMACVector{
			{"AA-BB-CC-DD-EE-FF", "aa:bb:cc:dd:ee:ff"},
			{"  aa:BB:cc-DD-ee:ff  ", "aa:bb:cc:dd:ee:ff"},
			{"", ""},
		},
		Redact: []redactVector{
			{
				Input:    `GET /login?password=secret&info=SRBX1data&chksum=abc123&username=u1`,
				Expected: `GET /login?password=<REDACTED>&info=<REDACTED>&chksum=<REDACTED>&username=u1`,
			},
			{
				Input:    `{"username":"u1","password":"p@ss","info":"{SRBX1}xyz","chksum":"deadbeef"}`,
				Expected: `{"username":"u1","password":"<REDACTED>","info":"<REDACTED>","chksum":"<REDACTED>"}`,
			},
		},
		ProxyConflict: []proxyVector{
			{`Post "https://service.nwafu.edu.cn/home/index": read tcp 198.18.0.1:9718->198.18.0.11:443: wsarecv: An existing connection was forcibly closed by the remote host.`, true},
			{`kick request failed: Post "https://service.nwafu.edu.cn/home/delete": context deadline exceeded`, true},
			{`dial tcp 198.18.0.11:443: connectex: A connection attempt failed`, true},
			{`connection reset by peer`, true},
			{`E2553: Password is error`, false},
		},
	}
}

func TestProtocolVectors(t *testing.T) {
	vecPath := filepath.Join("..", "..", "testdata", "srun_vectors.json")
	if *updateVectors {
		vecs := buildReferenceVectors(t)
		if err := os.MkdirAll(filepath.Dir(vecPath), 0o755); err != nil {
			t.Fatal(err)
		}
		data, err := json.MarshalIndent(vecs, "", "  ")
		if err != nil {
			t.Fatal(err)
		}
		data = append(data, '\n')
		if err := os.WriteFile(vecPath, data, 0o644); err != nil {
			t.Fatal(err)
		}
		t.Logf("updated %s", vecPath)
		return
	}

	raw, err := os.ReadFile(vecPath)
	if err != nil {
		t.Fatalf("read vectors %s: %v", vecPath, err)
	}
	var vecs protocolVectors
	if err := json.Unmarshal(raw, &vecs); err != nil {
		t.Fatalf("unmarshal vectors: %v", err)
	}

	for _, tc := range vecs.HMACMD5 {
		if got := hmacMD5Hex(tc.Password, tc.Token); got != tc.Expected {
			t.Errorf("hmacMD5Hex(%q,%q) = %q, want %q", tc.Password, tc.Token, got, tc.Expected)
		}
	}
	for _, tc := range vecs.SHA1 {
		if got := sha1Hex(tc.Input); got != tc.Expected {
			t.Errorf("sha1Hex(%q) = %q, want %q", tc.Input, got, tc.Expected)
		}
	}
	for _, tc := range vecs.InfoAndChksum {
		c := &Client{Username: tc.Username, Password: tc.Password, IP: tc.IP, AcID: tc.AcID}
		md5Hex := hmacMD5Hex(tc.Password, tc.Challenge)
		if md5Hex != tc.ExpectedMD5 {
			t.Errorf("md5(%s) = %q, want %q", tc.Username, md5Hex, tc.ExpectedMD5)
		}
		info, err := c.getInfoString(tc.Challenge)
		if err != nil {
			t.Fatalf("getInfoString(%s): %v", tc.Username, err)
		}
		if info != tc.ExpectedInfo {
			t.Errorf("info(%s) = %q, want %q", tc.Username, info, tc.ExpectedInfo)
		}
		chksum := sha1Hex(c.chksumAdd(tc.Challenge, md5Hex, info))
		if chksum != tc.ExpectedChksum {
			t.Errorf("chksum(%s) = %q, want %q", tc.Username, chksum, tc.ExpectedChksum)
		}
	}
	for _, tc := range vecs.LoginSucceeded {
		if got := loginSucceeded(tc.Res, tc.Err, tc.ErrMsg); got != tc.Expected {
			t.Errorf("loginSucceeded(%q,%q,%q) = %v, want %v", tc.Res, tc.Err, tc.ErrMsg, got, tc.Expected)
		}
	}
	for _, tc := range vecs.ParseLoginInfo {
		info, err := parseLoginInfo(tc.Body, tc.IP)
		if !tc.ExpectOnline {
			if !errors.Is(err, ErrNotOnline) {
				t.Errorf("parseLoginInfo expected ErrNotOnline, got %v", err)
			}
			continue
		}
		if err != nil {
			t.Fatalf("parseLoginInfo unexpected err: %v", err)
		}
		if info.Username != tc.Username || info.Balance != tc.Balance || info.MAC != tc.MAC || info.UsedMB != tc.UsedMB {
			t.Errorf("parseLoginInfo = %+v, want user=%q bal=%q mac=%q mb=%v", info, tc.Username, tc.Balance, tc.MAC, tc.UsedMB)
		}
	}
	for _, tc := range vecs.ParseHomePage {
		csrf, sessions, err := parseHomePage(tc.HTML)
		if err != nil {
			t.Fatalf("parseHomePage err: %v", err)
		}
		if csrf.FieldName != tc.ExpectedFieldName || csrf.Token != tc.ExpectedToken {
			t.Errorf("csrf = %+v, want field=%q tok=%q", csrf, tc.ExpectedFieldName, tc.ExpectedToken)
		}
		if len(sessions) != len(tc.ExpectedSessions) {
			t.Fatalf("sessions len = %d, want %d", len(sessions), len(tc.ExpectedSessions))
		}
		for i, want := range tc.ExpectedSessions {
			if sessions[i].ID != want.ID || sessions[i].MAC != want.MAC {
				t.Errorf("session[%d] = %+v, want %+v", i, sessions[i], want)
			}
		}
	}
	for _, tc := range vecs.ParseMACAuth {
		csrf, entries, err := parseMACAuthPage(tc.HTML)
		if err != nil {
			t.Fatalf("parseMACAuthPage err: %v", err)
		}
		if csrf.FieldName != tc.ExpectedFieldName || csrf.Token != tc.ExpectedToken {
			t.Errorf("mac-auth csrf = %+v, want field=%q tok=%q", csrf, tc.ExpectedFieldName, tc.ExpectedToken)
		}
		if len(entries) != len(tc.ExpectedEntries) {
			t.Fatalf("entries len = %d, want %d", len(entries), len(tc.ExpectedEntries))
		}
		for i, want := range tc.ExpectedEntries {
			if entries[i].MAC != want.MAC || entries[i].Raw != want.Raw {
				t.Errorf("entry[%d] = %+v, want %+v", i, entries[i], want)
			}
		}
	}
	for _, tc := range vecs.NormalizeMAC {
		if got := NormalizeMAC(tc.Input); got != tc.Expected {
			t.Errorf("NormalizeMAC(%q) = %q, want %q", tc.Input, got, tc.Expected)
		}
	}
	for _, tc := range vecs.Redact {
		if got := redactSensitive(tc.Input); got != tc.Expected {
			t.Errorf("redactSensitive(%q) = %q, want %q", tc.Input, got, tc.Expected)
		}
	}
	for _, tc := range vecs.ProxyConflict {
		got := proxyHint(errors.New(tc.ErrorText)) != ""
		if got != tc.Expected {
			t.Errorf("proxyHint(%q) = %v, want %v", tc.ErrorText, got, tc.Expected)
		}
	}
}
