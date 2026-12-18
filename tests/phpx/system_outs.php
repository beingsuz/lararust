<?php

namespace Cases;

class SystemOuts
{
    public function run()
    {
        $output = ['seed'];
        $last = exec('printf "a\nb  \n"', $output, $code);
        $sealed = openssl_encrypt('hello gcm', 'aes-256-gcm', '0123456789abcdef0123456789abcdef', 0, 'abcdefghijkl', $tag, 'a25433');
        $plain = openssl_decrypt($sealed, 'aes-256-gcm', '0123456789abcdef0123456789abcdef', 0, 'abcdefghijkl', $tag, 'a25433');
        $bare = exec('echo solo');
        return [$last, $output, $code, $sealed, strlen($tag), $plain === 'hello gcm', $bare];
    }
}
