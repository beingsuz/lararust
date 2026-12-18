<?php

namespace Cases;

class BuiltinNamedArgs
{
    public function run()
    {
        return [
            preg_split('/\s+/', trim(''), flags: PREG_SPLIT_NO_EMPTY),
            preg_split('/,/', 'a,,b', flags: PREG_SPLIT_NO_EMPTY),
            htmlspecialchars('<a "b">', double_encode: false),
            str_pad('x', 5, pad_type: STR_PAD_LEFT),
            json_encode(['a' => 1], flags: JSON_PRETTY_PRINT),
            array_slice([1, 2, 3, 4], 1, preserve_keys: true),
            implode(separator: '-', array: ['a', 'b']),
            in_array('1', [1, 2], strict: true),
            round(2.555, precision: 2),
            number_format(1234.5, decimals: 1, thousands_separator: ' '),
        ];
    }
}
