<!DOCTYPE html>
<html lang="<?php echo htmlspecialchars($lang); ?>" >

<head>
    <meta name="csrf-token" content="<?php echo $token; ?>">
    <title>
        <?php echo $title; ?>
            </title>
<?php if($show): ?>
    <p>shown</p>
<?php endif; ?>
<?php foreach ($items as $i): ?><li><?php echo $i; ?></li><?php endforeach; ?>
</head>
