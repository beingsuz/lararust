<?php

namespace Cases;

class PregVertical
{
    public function run()
    {
        $html = "<style>\n    a {\n\tcolor: red;\n    }\n</style>";
        return [
            preg_replace('~(\v|\t|\s{2,})~m', '', $html),
            preg_split('/\v+/', "a\nb\r\nc"),
            preg_replace('/\V/', 'x', "ab\ncd"),
            preg_replace('/\H+/', '_', "ab cd\te"),
            preg_match_all('/[\v]/', "1\n2\r3", $m),
        ];
    }
}
