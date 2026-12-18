<?php

namespace Cases;

trait HasDiscovered
{
    protected array $resources = [];

    public function discoverResources(string $in): static
    {
        $this->discoverComponents('Base', $this->resources, directory: $in, namespace: 'App');
        return $this;
    }

    public function discoverComponents(string $baseClass, array &$register, ?string $directory, ?string $namespace): void
    {
        foreach (['a', 'b'] as $file) {
            $register["$directory/$file"] = "$namespace\\$file";
        }
    }

    public function getResources(): array
    {
        return array_values($this->resources);
    }
}

class DiscoverPanel
{
    use HasDiscovered;
}

class TraitByrefProperty
{
    public function run()
    {
        return (new DiscoverPanel())->discoverResources('/x')->getResources();
    }
}
