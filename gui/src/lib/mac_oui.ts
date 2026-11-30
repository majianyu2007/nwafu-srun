export interface MacMeta {
  vendor: string | null;
  randomized: boolean;
}

const OUI_VENDORS: Readonly<Record<string, string>> = {
  // Apple
  '000393': 'Apple', '001CB3': 'Apple', '002500': 'Apple', '0026B0': 'Apple',
  '040CCE': 'Apple', '041552': 'Apple', '04DB56': 'Apple', '086698': 'Apple',
  '109ADD': 'Apple', '14109F': 'Apple', '18AF61': 'Apple', '1C36BB': 'Apple',
  '2078F0': 'Apple', '24A074': 'Apple', '28CFDA': 'Apple', '2C1F23': 'Apple',
  '34363B': 'Apple', '38C986': 'Apple', '3C0754': 'Apple', '3C15C2': 'Apple',
  '40331A': 'Apple', '40B395': 'Apple', '44D884': 'Apple', '48D705': 'Apple',
  '4C57CA': 'Apple', '542696': 'Apple', '5855CA': 'Apple', '5CF7E6': 'Apple',
  '600308': 'Apple', '60F81D': 'Apple', '64A5C3': 'Apple', '685B35': 'Apple',
  '6C4008': 'Apple', '701124': 'Apple', '705681': 'Apple', '74E1B6': 'Apple',
  '7831C1': 'Apple', '7C6D62': 'Apple', '80E650': 'Apple', '843835': 'Apple',
  '8863DF': 'Apple', '8C8590': 'Apple', '907240': 'Apple', '94E96A': 'Apple',
  '9801A7': 'Apple', '9C207B': 'Apple', 'A45E60': 'Apple', 'A483E7': 'Apple',
  'A82066': 'Apple', 'A8667F': 'Apple', 'ACBC32': 'Apple', 'B03495': 'Apple',
  'B418D1': 'Apple', 'B8098A': 'Apple', 'B8E856': 'Apple', 'BC52B7': 'Apple',
  'C0CECD': 'Apple', 'C42C03': 'Apple', 'C82A14': 'Apple', 'CC088D': 'Apple',
  'D0034B': 'Apple', 'D49A20': 'Apple', 'D83062': 'Apple', 'DC2B2A': 'Apple',
  'E0B9BA': 'Apple', 'E4CE8F': 'Apple', 'E80688': 'Apple', 'EC3586': 'Apple',
  'F01898': 'Apple', 'F0D1A9': 'Apple', 'F45C89': 'Apple', 'F81EDF': 'Apple',
  'FC253F': 'Apple',

  // Intel
  '001302': 'Intel', '001500': 'Intel', '001B77': 'Intel', '001E64': 'Intel',
  '00216A': 'Intel', '0024D7': 'Intel', '04D4C4': 'Intel', '08D40C': 'Intel',
  '0C8BFD': 'Intel', '1002B5': 'Intel', '14ABC5': 'Intel', '185E0F': 'Intel',
  '1C697A': 'Intel', '247703': 'Intel', '28B2BD': 'Intel', '302432': 'Intel',
  '340286': 'Intel', '3413E8': 'Intel', '3C970E': 'Intel', '40A3CC': 'Intel',
  '448500': 'Intel', '4851B7': 'Intel', '4C3488': 'Intel', '5076AF': 'Intel',
  '54E1AD': 'Intel', '58946B': 'Intel', '5C514F': 'Intel', '605718': 'Intel',
  '648099': 'Intel', '6805CA': 'Intel', '6C2995': 'Intel', '701CE7': 'Intel',
  '74E50B': 'Intel', '78929C': 'Intel', '7C7A91': 'Intel', '8086F2': 'Intel',
  '843A4B': 'Intel', '887873': 'Intel', '8C8D28': 'Intel', '902E1C': 'Intel',
  '94659C': 'Intel', '983B8F': 'Intel', '9C2A70': 'Intel', 'A088B4': 'Intel',
  'A434D9': 'Intel', 'A8A159': 'Intel', 'AC7BA1': 'Intel', 'B0359F': 'Intel',
  'B46BFC': 'Intel', 'B808CF': 'Intel', 'BC7737': 'Intel', 'C0B6F9': 'Intel',
  'C48E8F': 'Intel', 'C85B76': 'Intel', 'CC2F71': 'Intel', 'D05099': 'Intel',
  'D43D7E': 'Intel', 'D8FC93': 'Intel', 'DC5360': 'Intel', 'E09467': 'Intel',
  'E4B318': 'Intel', 'E8B1FC': 'Intel', 'ECF4BB': 'Intel', 'F0D5BF': 'Intel',
  'F48C50': 'Intel', 'F81654': 'Intel', 'FC4596': 'Intel',

  // Huawei
  '001882': 'Huawei', '00259E': 'Huawei', '00464B': 'Huawei', '00E0FC': 'Huawei',
  '04021F': 'Huawei', '04BD70': 'Huawei', '0819A6': 'Huawei', '0C37DC': 'Huawei',
  '101B54': 'Huawei', '14B968': 'Huawei', '18C58A': 'Huawei', '2008ED': 'Huawei',
  '240995': 'Huawei', '283152': 'Huawei', '2C9D1E': 'Huawei', '30D17E': 'Huawei',
  '346BD3': 'Huawei', '38BC01': 'Huawei', '3C4711': 'Huawei', '404D8E': 'Huawei',
  '4846FB': 'Huawei', '4C5499': 'Huawei', '509F27': 'Huawei', '548998': 'Huawei',
  '5C4CA9': 'Huawei', '60DE44': 'Huawei', '643E8C': 'Huawei', '68A0F6': 'Huawei',
  '70723C': 'Huawei', '74A063': 'Huawei', '781DBA': 'Huawei', '7CA23E': 'Huawei',
  '8038BC': 'Huawei', '84A8E4': 'Huawei', '8828B3': 'Huawei', '8C34FD': 'Huawei',
  '904E2B': 'Huawei', '94049C': 'Huawei', '9C28EF': 'Huawei', 'A49947': 'Huawei',
  'AC853D': 'Huawei', 'B05B67': 'Huawei', 'B41513': 'Huawei', 'BC7670': 'Huawei',
  'C4072F': 'Huawei', 'C8D15E': 'Huawei', 'CC53B5': 'Huawei', 'D07AB5': 'Huawei',
  'D46AA8': 'Huawei', 'DC9914': 'Huawei', 'E0247F': 'Huawei', 'E468A3': 'Huawei',
  'E8CD2D': 'Huawei', 'F4559C': 'Huawei', 'F84A73': 'Huawei', 'FC48EF': 'Huawei',

  // Xiaomi
  '009EC8': 'Xiaomi', '04CF8C': 'Xiaomi', '0C1DAF': 'Xiaomi', '102AB3': 'Xiaomi',
  '14F65A': 'Xiaomi', '185936': 'Xiaomi', '2047DA': 'Xiaomi', '286C07': 'Xiaomi',
  '28E31F': 'Xiaomi', '3480B3': 'Xiaomi', '34CE00': 'Xiaomi', '38A4ED': 'Xiaomi',
  '3C286D': 'Xiaomi', '40313C': 'Xiaomi', '44237C': 'Xiaomi', '50642B': 'Xiaomi',
  '508F4C': 'Xiaomi', '5448E6': 'Xiaomi', '584498': 'Xiaomi', '60AB67': 'Xiaomi',
  '640980': 'Xiaomi', '64B473': 'Xiaomi', '68DFDD': 'Xiaomi', '742344': 'Xiaomi',
  '7451BA': 'Xiaomi', '7802F8': 'Xiaomi', '7811DC': 'Xiaomi', '7C1DD9': 'Xiaomi',
  '80AD16': 'Xiaomi', '88C397': 'Xiaomi', '8CBEBE': 'Xiaomi', '98FAE3': 'Xiaomi',
  '9C99A0': 'Xiaomi', 'A086C6': 'Xiaomi', 'A47733': 'Xiaomi', 'AC233F': 'Xiaomi',
  'B0E235': 'Xiaomi', 'C40BCB': 'Xiaomi', 'C46AB7': 'Xiaomi', 'D4970B': 'Xiaomi',
  'EC4118': 'Xiaomi', 'F0B429': 'Xiaomi', 'F48B32': 'Xiaomi', 'F8A45F': 'Xiaomi',
  'FC64BA': 'Xiaomi',

  // Samsung
  '0000F0': 'Samsung', '001247': 'Samsung', '0015B9': 'Samsung', '001A8A': 'Samsung',
  '002119': 'Samsung', '002454': 'Samsung', '0808C2': 'Samsung', '101DC0': 'Samsung',
  '1449E0': 'Samsung', '183A2D': 'Samsung', '2013E0': 'Samsung', '244B81': 'Samsung',
  '28BAB5': 'Samsung', '30CDA7': 'Samsung', '3423BA': 'Samsung', '38AA3C': 'Samsung',
  '400E85': 'Samsung', '485A3F': 'Samsung', '5001BB': 'Samsung', '5492BE': 'Samsung',
  '5C0A5B': 'Samsung', '60AF6D': 'Samsung', '684898': 'Samsung', '70F927': 'Samsung',
  '78471D': 'Samsung', '8018A7': 'Samsung', '8425DB': 'Samsung', '88329B': 'Samsung',
  '90187C': 'Samsung', '94350A': 'Samsung', '9852B1': 'Samsung', 'A00798': 'Samsung',
  'A80600': 'Samsung', 'B072BF': 'Samsung', 'B479A7': 'Samsung', 'BC4486': 'Samsung',
  'C0BDD1': 'Samsung', 'C4576E': 'Samsung', 'CC07AB': 'Samsung', 'D022BE': 'Samsung',
  'D890E8': 'Samsung', 'E4121D': 'Samsung', 'EC1F72': 'Samsung', 'F025B7': 'Samsung',
  'F409D8': 'Samsung', 'F8042E': 'Samsung',

  // Realtek
  '00E04C': 'Realtek', '0013EF': 'Realtek', '00241D': 'Realtek', '085700': 'Realtek',
  '10FEED': 'Realtek', '1C6F65': 'Realtek', '240A64': 'Realtek', '3085A9': 'Realtek',
  '48E244': 'Realtek', '5404A6': 'Realtek', '6C626D': 'Realtek', '74D435': 'Realtek',
  '80FA5B': 'Realtek', '902B34': 'Realtek', 'B8975A': 'Realtek', 'C86000': 'Realtek',

  // MediaTek
  '000CE7': 'MediaTek', '0017A5': 'MediaTek', '105172': 'MediaTek', '2059A0': 'MediaTek',
  '30B49E': 'MediaTek', '4C11BF': 'MediaTek', '68A86D': 'MediaTek', '7C8BCA': 'MediaTek',
  '8C5973': 'MediaTek', '9C65F9': 'MediaTek', 'B0487A': 'MediaTek', 'C83A35': 'MediaTek',
  'DCFE18': 'MediaTek', 'E894F6': 'MediaTek',

  // Qualcomm
  '00037F': 'Qualcomm', '001374': 'Qualcomm', '00A0C6': 'Qualcomm', '04F021': 'Qualcomm',
  '0C96E6': 'Qualcomm', '18CF5E': 'Qualcomm', '240AC4': 'Qualcomm', '484520': 'Qualcomm',
  '50C7BF': 'Qualcomm', '647002': 'Qualcomm', '7845C4': 'Qualcomm', '9487E0': 'Qualcomm',
  'A42BB0': 'Qualcomm', 'C46E1F': 'Qualcomm', 'D46E0E': 'Qualcomm', 'E4F042': 'Qualcomm',

  // Lenovo
  '00061B': 'Lenovo', '0012FE': 'Lenovo', '00215E': 'Lenovo', '1436C6': 'Lenovo',
  '207693': 'Lenovo', '28D244': 'Lenovo', '30E171': 'Lenovo', '40F02F': 'Lenovo',
  '503EAA': 'Lenovo', '54EE75': 'Lenovo', '60D9C7': 'Lenovo', '6C0B84': 'Lenovo',
  '705A0F': 'Lenovo', '80CE62': 'Lenovo', '88708C': 'Lenovo', '98FFD0': 'Lenovo',
  'A44CC8': 'Lenovo', 'D46D6D': 'Lenovo', 'E86A64': 'Lenovo', 'F0761C': 'Lenovo',

  // TP-Link
  '002719': 'TP-Link', '14CC20': 'TP-Link', '18A6F7': 'TP-Link', '1C3BF3': 'TP-Link',
  '30B5C2': 'TP-Link', '50BD5F': 'TP-Link', '54A703': 'TP-Link', '60E327': 'TP-Link',
  '6466B3': 'TP-Link', '6C5AB0': 'TP-Link', '704F57': 'TP-Link', '8416F9': 'TP-Link',
  '90F652': 'TP-Link', 'A0F3C1': 'TP-Link', 'B04E26': 'TP-Link', 'C025E9': 'TP-Link',
  'C4E984': 'TP-Link', 'D80D17': 'TP-Link', 'E4D332': 'TP-Link', 'EC086B': 'TP-Link',
  'F4F26D': 'TP-Link',

  // Asus
  '000C6E': 'Asus', '0011D8': 'Asus', '0015F2': 'Asus', '001FC6': 'Asus',
  '049226': 'Asus', '08606E': 'Asus', '10BF48': 'Asus', '14DDA9': 'Asus',
  '1C872C': 'Asus', '2C56DC': 'Asus', '305A3A': 'Asus', '38D547': 'Asus',
  '40167E': 'Asus', '50465D': 'Asus', '6045CB': 'Asus', '708BCD': 'Asus',
  '74D02B': 'Asus', '88D7F6': 'Asus', '9C5C8E': 'Asus', 'AC220B': 'Asus',
  'B06EBF': 'Asus', 'BCEE7B': 'Asus', 'D850E6': 'Asus', 'E03F49': 'Asus',
  'F46D04': 'Asus',

  // Microsoft
  '000D3A': 'Microsoft', '00125A': 'Microsoft', '00155D': 'Microsoft', '0017FA': 'Microsoft',
  '001DD8': 'Microsoft', '0050F2': 'Microsoft', '281878': 'Microsoft', '3059B7': 'Microsoft',
  '485073': 'Microsoft', '501AC5': 'Microsoft', '5882A8': 'Microsoft', '6045BD': 'Microsoft',
  '7C1E52': 'Microsoft', '985FD3': 'Microsoft', 'B4AE2B': 'Microsoft', 'C83F26': 'Microsoft',
  'E498D1': 'Microsoft',

  // Dell
  '00065B': 'Dell', '000874': 'Dell', '000BDB': 'Dell', '001143': 'Dell',
  '001422': 'Dell', '00188B': 'Dell', '001D09': 'Dell', '00219B': 'Dell',
  '0024E8': 'Dell', '141877': 'Dell', '180373': 'Dell', '24B6FD': 'Dell',
  '3417EB': 'Dell', '44A842': 'Dell', '549F35': 'Dell', '74867A': 'Dell',
  '842B2B': 'Dell', '90B11C': 'Dell', 'B083FE': 'Dell', 'D4BED9': 'Dell',
  'E4B97A': 'Dell', 'F01FAF': 'Dell', 'F8BC12': 'Dell',

  // HP
  '000802': 'HP', '001083': 'HP', '001438': 'HP', '0017A4': 'HP',
  '001CC4': 'HP', '00215A': 'HP', '0025B3': 'HP', '10604B': 'HP',
  '18A905': 'HP', '2C27D7': 'HP', '3C4A92': 'HP', '40A8F0': 'HP',
  '5C8A38': 'HP', '6C3BE5': 'HP', '78E7D1': 'HP', '80C16E': 'HP',
  '9457A5': 'HP', 'A0D3C1': 'HP', 'B499BA': 'HP', 'C8CBB8': 'HP',
  'D4C9EF': 'HP', 'EC9A74': 'HP', 'FC15B4': 'HP',

  // Sony
  '00014A': 'Sony', '0013A9': 'Sony', '0019C5': 'Sony', '001D0D': 'Sony',
  '0024BE': 'Sony', '18002D': 'Sony', '280DFC': 'Sony', '3017C8': 'Sony',
  '402BA1': 'Sony', '544249': 'Sony', '709E29': 'Sony', '78843C': 'Sony',
  '88C663': 'Sony', 'A8E3EE': 'Sony', 'BC60A7': 'Sony', 'D8D43C': 'Sony',
  'F0BF97': 'Sony', 'FC0FE6': 'Sony',

  // Nintendo
  '0009BF': 'Nintendo', '0017AB': 'Nintendo', '00191D': 'Nintendo', '001AE9': 'Nintendo',
  '001B7A': 'Nintendo', '001CBE': 'Nintendo', '001F32': 'Nintendo', '0022AA': 'Nintendo',
  '0024F3': 'Nintendo', '002709': 'Nintendo', '0403D6': 'Nintendo', '182A7B': 'Nintendo',
  '2C10C1': 'Nintendo', '34AF2C': 'Nintendo', '40D28A': 'Nintendo', '40F407': 'Nintendo',
  '58BDA3': 'Nintendo', '78A2A0': 'Nintendo', '7CBB8A': 'Nintendo', '98415C': 'Nintendo',
  '98B6E9': 'Nintendo', 'A45C27': 'Nintendo', 'B8AE6E': 'Nintendo', 'CCFB65': 'Nintendo',
  'D86BF7': 'Nintendo', 'E00C7F': 'Nintendo', 'E84ECE': 'Nintendo', 'F0B5D1': 'Nintendo',
};

export function inspectMac(mac: string): MacMeta {
  const hex = (mac || '').replace(/[^a-fA-F0-9]/g, '').toUpperCase();
  if (hex.length < 6) return { vendor: null, randomized: false };
  const b0 = parseInt(hex.slice(0, 2), 16);
  if ((b0 & 0x02) !== 0 && (b0 & 0x01) === 0) {
    return { vendor: null, randomized: true };
  }
  const vendor = OUI_VENDORS[hex.slice(0, 6)] ?? null;
  return { vendor, randomized: false };
}
