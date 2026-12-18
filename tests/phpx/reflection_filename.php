<?php

namespace Cases;

class ReflectionFilename
{
    public function run()
    {
        $file = (new \ReflectionClass(self::class))->getFileName();
        return [basename($file), is_file($file), basename(dirname($file)), (new \ReflectionClass(\ArrayObject::class))->getFileName()];
    }
}
