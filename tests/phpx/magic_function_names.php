<?php

namespace Cases;

function magicHelper()
{
    return [__FUNCTION__, __METHOD__];
}

class MagicFunctionNames
{
    public function error()
    {
        return [__FUNCTION__, __METHOD__];
    }

    public function run()
    {
        $f = function () {
            return __FUNCTION__;
        };
        return [$this->error(), magicHelper(), strlen($f()) > 0, __FUNCTION__];
    }
}
