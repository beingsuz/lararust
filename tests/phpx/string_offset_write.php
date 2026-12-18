<?php

namespace Cases;

class StringOffsetWrite
{
    public function run()
    {
        $bytes = random_bytes(16);
        $bytes = str_repeat("\x00", 16);
        $bytes[6] = chr(ord($bytes[6]) & 0x0f | (4 & 0x0f) << 4);
        $bytes[8] = chr(ord($bytes[8]) & 0x3f | 0x80);
        $s = 'hello';
        $s[0] = 'J';
        $s[-1] = 'y';
        $s[7] = '!';
        $t = 'abc';
        try {
            $t[1] = 'XYZ';
        } catch (\ErrorException $e) {
            $t .= '|' . $e->getMessage();
        }
        try {
            $u = 'abc';
            $u[0] = '';
            $err = null;
        } catch (\Error $e) {
            $err = $e->getMessage();
        }
        return [bin2hex($bytes), $s, $t, $err];
    }
}
